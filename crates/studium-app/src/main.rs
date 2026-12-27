#![forbid(unsafe_code)]
#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

use rune::tok::{TextStyle, radius, type_};
use rune::{
    Align, AppSpec, Color, Cursor, Cx, Drag, El, GrowthSpec, Key, KeyEvent, Latest, LineCap, Live,
    Phase, Pixels, PositionedText, ScrollSpec, Shape, Side, TextEdit, TextHighlight, Transition,
    Tx, canvas, col, el, positioned_text, row, text, text_input,
};
use std::collections::{BTreeMap, BTreeSet};
use std::ops::Range;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, OnceLock};
use studium_cite::{fallback_reference, format_bibliography};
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
    link_draft: TextEdit,
    link_editing: bool,
    images: std::collections::BTreeMap<String, NoteImageMeta>,
}

#[derive(Debug, Clone, Default)]
struct NoteImageMeta {
    src: String,
    alt: String,
    width: Option<f32>,
    height: Option<f32>,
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
    sidebar_open: bool,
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

mod controls;
mod design;
mod duplicates;
mod ebook;
use duplicates::*;
use ebook::*;
mod details;
mod l10n;
mod library;
mod library_view;
mod menus;
mod notes;
mod pdf_tools;
mod reader;
mod settings;
mod workspace;
use controls::*;
use design::*;
use details::*;
use l10n::{count_items, negotiate_system_locale, selected_items, tr};
use library::*;
use library_view::*;
use menus::*;
use notes::*;
use pdf_tools::*;
use reader::*;
use settings::*;
use workspace::*;

struct ReadAloudState {
    item_id: ItemId,
    pdf: bool,
    page: u32,
    paused: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum SidebarPanel {
    WorkspaceCreate,
    CollectionActions,
    SavedSearchActions,
    FeedSubscribe,
    SyncSettings,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ResizePane {
    Nav,
    Inspector,
    ReaderRail,
}

const RESIZE_HANDLE_WIDTH: f32 = 6.0;
const NAV_WIDTH_MIN: f32 = 160.0;
const NAV_WIDTH_MAX: f32 = 360.0;
const INSPECTOR_WIDTH_MIN: f32 = 260.0;
const INSPECTOR_WIDTH_MAX: f32 = 420.0;
const RAIL_WIDTH_MIN: f32 = 188.0;
const RAIL_WIDTH_MAX: f32 = 340.0;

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
    pdf_tools: PdfToolsState,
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
    tag_menu: Option<TagMenu>,
    tag_renaming: Option<(String, TextEdit)>,
    collection_menu: Option<CollectionContextMenu>,
    open_menu: Option<&'static str>,
    extra_columns: BTreeSet<LibrarySortColumn>,
    column_order: Vec<LibrarySortColumn>,
    column_picker_open: bool,
    /// None follows the system theme; Some(true) forces dark, Some(false) light.
    theme_override: Option<bool>,
    layout: LayoutPreset,
    settings_open: bool,
    layout_save_error: Option<String>,
    theme_save_error: Option<String>,
    settings_return_focus: &'static str,
    sidebar_panel: Option<SidebarPanel>,
    feed_actions: Option<usize>,
    tag_actions: Option<String>,
    nav_widths: BTreeMap<LayoutPreset, f32>,
    inspector_widths: BTreeMap<LayoutPreset, f32>,
    reader_rail_widths: BTreeMap<LayoutPreset, f32>,
    resize_drag_origin: Option<f32>,
    reader_focus_mode: bool,
    tab_strip_rect: Live<[f32; 4]>,
    details_visible: bool,
    details_peek: bool,
    nav_open: bool,
    toolbar_menu: Option<&'static str>,
    reader_rail: u8,
    reader_annotations_visible: bool,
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
    annotation_custom_colors: BTreeMap<ItemId, TextEdit>,
    annotation_selection: std::collections::BTreeSet<ItemId>,
    annotation_texts: BTreeMap<ItemId, TextEdit>,
    evidence_quotes: BTreeMap<EvidenceId, TextEdit>,
    evidence_comments: BTreeMap<EvidenceId, TextEdit>,
    related_item_input: TextEdit,
    advanced_builder_open: bool,
    type_picker_open: bool,
    advanced_join_any: bool,
    advanced_clauses: Vec<AdvancedClauseEditor>,
    /// Which clause's picker dropdown is open, and whether it is the operator picker
    /// (false = field picker).
    advanced_picker_open: Option<(usize, bool)>,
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
pub(crate) enum ReaderPane {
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
    fit_mode: Option<bool>,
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
            fit_mode: None,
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
            AnnotationSidebarSort::Page => tr("Page"),
            AnnotationSidebarSort::Kind => tr("Kind"),
            AnnotationSidebarSort::Color => tr("Color"),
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
    pub(crate) fn preference_save_error(&self) -> Option<String> {
        match (&self.layout_save_error, &self.theme_save_error) {
            (Some(layout), Some(theme)) if layout == theme => Some(layout.clone()),
            (Some(layout), Some(theme)) => Some(format!("{layout}\n{theme}")),
            (Some(layout), None) => Some(layout.clone()),
            (None, Some(theme)) => Some(theme.clone()),
            (None, None) => None,
        }
    }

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
                (
                    items,
                    workspaces,
                    collections,
                    saved_searches,
                    feeds,
                    note_texts,
                    child_links,
                    tr("Library loaded").to_owned(),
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
            pdf_tools: PdfToolsState::default_state(),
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
            annotation_custom_colors: BTreeMap::new(),
            annotation_selection: std::collections::BTreeSet::new(),
            annotation_texts: BTreeMap::new(),
            evidence_quotes: BTreeMap::new(),
            evidence_comments: BTreeMap::new(),
            related_item_input: TextEdit::default(),
            advanced_builder_open: false,
            type_picker_open: false,
            advanced_join_any: false,
            advanced_clauses: vec![AdvancedClauseEditor::default()],
            advanced_picker_open: None,
            duplicate_field_choices: BTreeMap::new(),
            context_menu: None,
            tag_menu: None,
            tag_renaming: None,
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
            layout: Store::open(db)
                .ok()
                .and_then(|store| store.ui_state("ui.layout").ok().flatten())
                .and_then(|value| LayoutPreset::from_pref(&value))
                .unwrap_or_default(),
            settings_open: false,
            layout_save_error: None,
            theme_save_error: None,
            settings_return_focus: "appearance-open",
            sidebar_panel: None,
            feed_actions: None,
            tag_actions: None,
            nav_widths: BTreeMap::new(),
            inspector_widths: BTreeMap::new(),
            reader_rail_widths: BTreeMap::new(),
            resize_drag_origin: None,
            reader_focus_mode: false,
            tab_strip_rect: Live::new([0.0; 4]),
            details_visible: true,
            details_peek: false,
            nav_open: false,
            toolbar_menu: None,
            reader_rail: 0,
            reader_annotations_visible: true,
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
            self.note_editor.images.clear();
            TextEdit::new(note.plain_text.clone())
                .rich()
                .allow_color(true)
        } else {
            let transformed = note_html_to_editor(&note.html, &mut self.note_editor.images);
            register_note_images(&self.note_editor.images);
            TextEdit::from_html_with_color(&transformed)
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

#[cfg(not(test))]
fn default_db_path() -> PathBuf {
    studium_store::default_db_path()
}

// Tests parallelize within the binary; State::default() must never hydrate
// from or write to a database another test is using, so every call gets a
// unique temp path instead of the shared production database.
#[cfg(test)]
fn default_db_path() -> PathBuf {
    static NEXT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    std::env::temp_dir().join(format!(
        "studium-default-test-{}-{}.db",
        std::process::id(),
        NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
    ))
}

fn reader_tab_title(s: &State, attachment_id: ItemId) -> String {
    s.items
        .iter()
        .find(|item| item.id == attachment_id)
        .map(|item| item.title())
        .filter(|title| !title.trim().is_empty())
        .unwrap_or_else(|| tr("Document").to_owned())
}

fn tab_strip(s: &State, design: &Design) -> El {
    let p = design.palette;
    let library_active = s.reader.is_none() && s.ebook.is_none() && !s.pdf_tools.open;
    let mut strip = row()
        .key("tab-strip")
        .h(36.0)
        .w_full()
        .px(6.0)
        .gap(4.0)
        .center_y()
        .fill(p.quiet)
        .border_sides([0.0, 0.0, 0.0, 1.0], p.rule);
    let mut scroller = row()
        .key("tab-strip-scroll")
        .grow(1.0)
        .min_w(0.0)
        .h(36.0)
        .gap(4.0)
        .center_y()
        .on_layout(|s: &mut State, rect: [f32; 4]| {
            s.tab_strip_rect.set(rect);
        })
        .scroll_x();
    scroller = scroller.child(
        row()
            .key("tab-library")
            .role("button")
            .label(tr("My Library"))
            .focusable(true)
            .press_on_return()
            .focus_ring(2.0, 2.0, p.focus)
            .h(28.0)
            .w_fit()
            .px(12.0)
            .center()
            .gap(6.0)
            .radius(3.0)
            .fill(if library_active {
                p.selected
            } else {
                Color::TRANSPARENT
            })
            .hover(p.inset)
            .border_sides(
                [0.0, 0.0, 0.0, if library_active { 2.0 } else { 0.0 }],
                p.lead,
            )
            .on_press(|s: &mut State| {
                park_active_reader(s);
            })
            .child(icon("library", p.lead, 14.0))
            .child(text(tr("My Library")).font(design.label()).color(p.ink)),
    );
    let pdf_tools_active = s.pdf_tools.open;
    scroller = scroller.child(
        row()
            .key("tab-pdf-tools")
            .role("tab")
            .label(tr("PDF Tools"))
            .checked(pdf_tools_active)
            .focusable(true)
            .press_on_return()
            .focus_ring(2.0, 2.0, p.focus)
            .h(28.0)
            .w_fit()
            .px(12.0)
            .center()
            .gap(6.0)
            .radius(3.0)
            .fill(if pdf_tools_active {
                p.selected
            } else {
                Color::TRANSPARENT
            })
            .hover(p.inset)
            .border_sides(
                [0.0, 0.0, 0.0, if pdf_tools_active { 2.0 } else { 0.0 }],
                p.lead,
            )
            .on_press(|s: &mut State| {
                if !s.pdf_tools.open {
                    park_active_reader(s);
                    open_pdf_tools(s);
                }
            })
            .child(icon(
                "pages",
                if pdf_tools_active {
                    p.lead
                } else {
                    p.supporting
                },
                14.0,
            ))
            .child(
                text(tr("PDF Tools"))
                    .font(if pdf_tools_active {
                        design.label()
                    } else {
                        design.body()
                    })
                    .color(if pdf_tools_active {
                        p.ink
                    } else {
                        p.supporting
                    }),
            ),
    );
    for (tab_index, attachment_id) in s.reader_tabs.iter().enumerate() {
        let active = s
            .reader
            .as_ref()
            .is_some_and(|reader| reader.attachment_item_id == *attachment_id)
            || s.ebook
                .as_ref()
                .is_some_and(|ebook| ebook.attachment_item_id == *attachment_id);
        let title = reader_tab_title(s, *attachment_id);
        let id = *attachment_id;
        let tab_key = format!("tab-doc-{tab_index}");
        let reveal_key = tab_key.clone();
        scroller = scroller.child(
            row()
                .key(tab_key)
                .role("button")
                .label(title.clone())
                .focusable(true)
                .press_on_return()
                .focus_ring(2.0, 2.0, p.focus)
                .drag_payload(id)
                .accepts_payload(move |_s: &State, payload| payload.is::<ItemId>())
                .on_payload_drop(move |s: &mut State, payload, _point, _| {
                    if let Some(dragged) = payload.downcast_ref::<ItemId>() {
                        reorder_reader_tab(s, *dragged, id);
                    }
                })
                .h(28.0)
                .w_fit()
                .pl(10.0)
                .pr(4.0)
                .gap(6.0)
                .center_y()
                .radius(3.0)
                .fill(if active {
                    p.selected
                } else {
                    Color::TRANSPARENT
                })
                .hover(p.inset)
                .border_sides([0.0, 0.0, 0.0, if active { 2.0 } else { 0.0 }], p.lead)
                .child(
                    text(title)
                        .font(if active {
                            design.label()
                        } else {
                            design.body()
                        })
                        .color(if active { p.ink } else { p.supporting })
                        .w(140.0)
                        .truncate(),
                )
                .child(
                    row()
                        .key(format!("tab-close-{tab_index}"))
                        .role("button")
                        .label(tr("Close tab"))
                        .focusable(true)
                        .focus_ring(2.0, 1.0, p.focus)
                        .w(20.0)
                        .h(20.0)
                        .center()
                        .radius(3.0)
                        .hover(p.inset)
                        .on_press(move |s: &mut State| {
                            close_reader_tab(s, id);
                        })
                        .child(icon("close", p.muted, 11.0)),
                )
                .on_press(move |s: &mut State, tx: &mut Tx| {
                    activate_reader_tab(s, id);
                    tx.scroll_into_view(format!("tab-doc-{tab_index}"));
                })
                .on_layout_tx(move |s: &mut State, rect: [f32; 4], tx: &mut Tx| {
                    if !active {
                        return;
                    }
                    let strip = s.tab_strip_rect.get();
                    if strip[2] > 0.0
                        && (rect[0] < strip[0] - 0.5
                            || rect[0] + rect[2] > strip[0] + strip[2] + 0.5)
                    {
                        tx.scroll_into_view(reveal_key.clone());
                    }
                }),
        );
    }
    strip = strip.child(scroller);
    if s.reader_tabs.len() > 2 {
        strip = strip.child(
            quiet_button(
                design,
                "tabs-overflow",
                tr("Open documents"),
                tr("Documents"),
            )
            .h(28.0)
            .on_press(|s: &mut State, tx: &mut Tx| {
                if s.toolbar_menu == Some("tabs") {
                    s.toolbar_menu = None;
                    return;
                }
                s.toolbar_menu = Some("tabs");
                s.open_menu = None;
                let active_id = s
                    .reader
                    .as_ref()
                    .map(|reader| reader.attachment_item_id)
                    .or_else(|| s.ebook.as_ref().map(|ebook| ebook.attachment_item_id));
                let focus_key = active_id
                    .and_then(|id| {
                        s.reader_tabs
                            .iter()
                            .position(|candidate| *candidate == id)
                            .map(|index| format!("tabs-menu-doc-{index}"))
                    })
                    .unwrap_or_else(|| "tabs-menu-library".to_owned());
                tx.focus(focus_key, true);
            }),
        );
    }
    strip
}
fn tabs_menu_overlay(s: &State, design: &Design) -> El {
    if s.toolbar_menu != Some("tabs") || s.reader_tabs.is_empty() {
        return el();
    }
    let p = design.palette;
    let entry_style = |active: bool| {
        row()
            .w_full()
            .h(design.control_height())
            .px(8.0)
            .gap(6.0)
            .center_y()
            .radius(3.0)
            .fill(if active {
                p.selected
            } else {
                Color::TRANSPARENT
            })
            .hover(p.inset)
    };
    let visible_rows = (s.reader_tabs.len() + 1).min(13) as f32;
    let list_height = (visible_rows * (design.control_height() + 2.0)).min(380.0);
    let mut entries = col().w_full().gap(2.0).child(
        entry_style(s.reader.is_none() && s.ebook.is_none())
            .key("tabs-menu-library")
            .role("button")
            .label(tr("My Library"))
            .focusable(true)
            .press_on_return()
            .focus_ring(2.0, 2.0, p.focus)
            .on_press(|s: &mut State| {
                s.toolbar_menu = None;
                park_active_reader(s);
            })
            .child(icon("library", p.lead, 14.0))
            .child(
                text(tr("My Library"))
                    .font(design.body())
                    .color(p.ink)
                    .grow(1.0),
            ),
    );
    for (tab_index, attachment_id) in s.reader_tabs.iter().enumerate() {
        let active = s
            .reader
            .as_ref()
            .is_some_and(|reader| reader.attachment_item_id == *attachment_id)
            || s.ebook
                .as_ref()
                .is_some_and(|ebook| ebook.attachment_item_id == *attachment_id);
        let title = reader_tab_title(s, *attachment_id);
        let id = *attachment_id;
        let label = if active {
            format!("{title}, active document")
        } else {
            title.clone()
        };
        entries = entries.child(
            entry_style(active)
                .key(format!("tabs-menu-doc-{tab_index}"))
                .role("button")
                .label(label)
                .checked(active)
                .focusable(true)
                .press_on_return()
                .focus_ring(2.0, 2.0, p.focus)
                .on_press(move |s: &mut State, tx: &mut Tx| {
                    s.toolbar_menu = None;
                    activate_reader_tab(s, id);
                    tx.scroll_into_view(format!("tab-doc-{tab_index}"));
                })
                .child(
                    el().w(2.0)
                        .h(16.0)
                        .fill(if active { p.lead } else { Color::TRANSPARENT }),
                )
                .child(
                    text(title.clone())
                        .font(if active {
                            design.label()
                        } else {
                            design.body()
                        })
                        .color(if active { p.ink } else { p.supporting })
                        .grow(1.0)
                        .truncate()
                        .help_when_truncated(title),
                ),
        );
    }
    let panel = col()
        .key("tabs-menu")
        .role("menu")
        .label(tr("Open documents"))
        .w(340.0)
        .padding(6.0)
        .radius(5.0)
        .fill(p.quiet)
        .border(1.0, p.strong_rule)
        .shadow(8.0, 18.0, p.shadow)
        .transition(Transition::none())
        .anchored_fit("tabs-overflow", Side::Bottom, Align::End, 4.0)
        .child(
            col()
                .key("tabs-menu-list")
                .w_full()
                .h(list_height)
                .min_h(0.0)
                .scroll(ScrollSpec {
                    stick_bottom: false,
                })
                .child(entries),
        );
    el().key("tabs-menu-layer")
        .w_full()
        .h_full()
        .absolute(0.0, 0.0)
        .child(
            el().key("tabs-menu-scrim")
                .w_full()
                .h_full()
                .absolute(0.0, 0.0)
                .on_press(|s: &mut State| s.toolbar_menu = None),
        )
        .child(panel)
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

fn view(s: &State, cx: &mut Cx<State>) -> El {
    bench_stamp("first_view");
    let design = design_for(s, cx);
    let focus_reading = s.reader_focus_mode && s.reader.is_some();
    let content = if s.pdf_tools.open {
        pdf_tools_view(s, cx)
    } else if s.ebook.is_some() {
        ebook_view(s, cx)
    } else if s.reader.is_some() {
        reader_view(s, cx)
    } else {
        library_view(s, cx)
    };
    let mut shell = col()
        .key("app-shell")
        .w_full()
        .h_full()
        .fill(design.palette.ground);
    if !focus_reading {
        shell = shell
            .child(menu_bar(s, &design))
            .child(tab_strip(s, &design));
    }
    shell = shell.child(
        col()
            .key("tab-content")
            .w_full()
            .grow(1.0)
            .min_h(0.0)
            .child(content),
    );
    if !focus_reading {
        shell = shell
            .child(menu_bar_overlay(s, &design))
            .child(tabs_menu_overlay(s, &design));
    }
    shell.child(settings_overlay(s, cx))
}

/// Application menu definitions: (menu key, trigger label, entries).
/// Each entry is (command key, label, enabled-state rule).
#[derive(Debug, Clone, Copy, PartialEq)]
struct ItemContextMenu {
    item_index: usize,
    x: f32,
    y: f32,
}

struct TagMenu {
    tag: String,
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

fn design_for(s: &State, cx: &Cx<State>) -> Design {
    Design::resolve(s.layout, effective_dark(s, cx), cx.system_text_scale())
}

/// Displayed navigation width for the active layout. A user resize is stored
/// per layout for the session; window constraints clamp only the display, so a
/// narrower window never overwrites the stored width.
pub(crate) fn library_nav_width(s: &State, design: &Design, viewport_w: f32) -> f32 {
    if design.preset == LayoutPreset::Fieldwork {
        return 264.0;
    }
    let requested = s
        .nav_widths
        .get(&design.preset)
        .copied()
        .unwrap_or_else(|| design.nav_width(viewport_w));
    requested
        .clamp(NAV_WIDTH_MIN, NAV_WIDTH_MAX)
        .min((viewport_w * 0.42).max(170.0))
}

pub(crate) fn library_inspector_width(s: &State, design: &Design, viewport_w: f32) -> f32 {
    let requested = s
        .inspector_widths
        .get(&design.preset)
        .copied()
        .unwrap_or_else(|| design.inspector_width(viewport_w));
    requested
        .clamp(INSPECTOR_WIDTH_MIN, INSPECTOR_WIDTH_MAX)
        .min((viewport_w * 0.34).max(240.0))
}

pub(crate) fn reader_rail_display_width(s: &State, design: &Design, viewport_w: f32) -> f32 {
    let requested = s
        .reader_rail_widths
        .get(&design.preset)
        .copied()
        .unwrap_or_else(|| design.reader_rail_width());
    requested
        .clamp(RAIL_WIDTH_MIN, RAIL_WIDTH_MAX)
        .min((viewport_w * 0.27).max(188.0))
}

fn resize_pane_bounds(pane: ResizePane) -> (f32, f32) {
    match pane {
        ResizePane::Nav => (NAV_WIDTH_MIN, NAV_WIDTH_MAX),
        ResizePane::Inspector => (INSPECTOR_WIDTH_MIN, INSPECTOR_WIDTH_MAX),
        ResizePane::ReaderRail => (RAIL_WIDTH_MIN, RAIL_WIDTH_MAX),
    }
}

/// Convert a horizontal divider movement into the target panel's width delta.
/// Navigation and the reading rail sit left of their content; the inspector
/// sits right of the table, so dragging its divider left grows it.
fn resize_pane_delta(pane: ResizePane, horizontal_delta: f32) -> f32 {
    match pane {
        ResizePane::Nav | ResizePane::ReaderRail => horizontal_delta,
        ResizePane::Inspector => -horizontal_delta,
    }
}

fn resize_pane_set(s: &mut State, pane: ResizePane, width: f32) {
    let (min, max) = resize_pane_bounds(pane);
    let width = width.clamp(min, max);
    match pane {
        ResizePane::Nav => {
            s.nav_widths.insert(s.layout, width);
        }
        ResizePane::Inspector => {
            s.inspector_widths.insert(s.layout, width);
        }
        ResizePane::ReaderRail => {
            s.reader_rail_widths.insert(s.layout, width);
        }
    }
}

pub(crate) fn resize_handle(
    design: &Design,
    key: &'static str,
    label: &'static str,
    pane: ResizePane,
    current_width: f32,
) -> El {
    let p = design.palette;
    el().key(key)
        .role("separator")
        .label(label)
        .focusable(true)
        .focus_ring(2.0, 1.0, p.focus)
        .w(RESIZE_HANDLE_WIDTH)
        .h_full()
        .center()
        .fill(p.ground)
        .hover(p.selected)
        .cursor(Cursor::ResizeColumn)
        .on_drag(move |s: &mut State, drag: &mut Drag, _| match drag.phase {
            Phase::Down => {
                s.resize_drag_origin = Some(current_width);
            }
            Phase::Move | Phase::Up => {
                let origin = s.resize_drag_origin.unwrap_or(current_width);
                resize_pane_set(s, pane, origin + resize_pane_delta(pane, drag.dx));
                if matches!(drag.phase, Phase::Up) {
                    s.resize_drag_origin = None;
                }
            }
        })
        .on_key(move |s: &mut State, event: &KeyEvent, tx: &mut Tx| {
            let step = if event.mods.shift { 24.0 } else { 12.0 };
            let horizontal = match event.key {
                Key::Left => -step,
                Key::Right => step,
                _ => return false,
            };
            resize_pane_set(s, pane, current_width + resize_pane_delta(pane, horizontal));
            tx.instant();
            true
        })
        .child(el().w(1.0).h_full().fill(p.strong_rule))
}

fn apply_layout_preset(s: &mut State, preset: LayoutPreset) {
    if s.layout == preset {
        return;
    }
    s.layout = preset;
    s.open_menu = None;
    s.toolbar_menu = None;
    let saved = Store::open(s.db_path.clone())
        .map_err(|error| error.to_string())
        .and_then(|store| {
            store
                .set_ui_state("ui.layout", preset.as_pref())
                .map_err(|error| error.to_string())
        });
    let fit = s
        .reader
        .as_ref()
        .and_then(|reader| reader.active().fit_mode);
    match saved {
        Ok(()) => {
            s.layout_save_error = None;
            if let Some(fit_page) = fit {
                apply_reader_fit(s, fit_page);
            }
            let mut status = tr("Layout changed").to_owned() + ": " + preset.label();
            if let Some(error) = s.preference_save_error() {
                status = format!("{status} · {error}");
            }
            s.status = status;
        }
        Err(error) => {
            if let Some(fit_page) = fit {
                apply_reader_fit(s, fit_page);
            }
            let message = format!(
                "{} ({error})",
                tr("Layout changed for this session, but the preference could not be saved")
            );
            s.layout_save_error = Some(message);
            s.status = s.preference_save_error().unwrap_or_default();
        }
    }
}

fn set_theme_override(s: &mut State, theme: Option<bool>) {
    s.theme_override = theme;
    let value = match theme {
        Some(true) => "dark",
        Some(false) => "light",
        None => "system",
    };
    let saved = Store::open(s.db_path.clone())
        .map_err(|error| error.to_string())
        .and_then(|store| {
            store
                .set_ui_state("ui.theme", value)
                .map_err(|error| error.to_string())
        });
    match saved {
        Ok(()) => {
            let previous = s.theme_save_error.take();
            if let Some(error) = s.preference_save_error() {
                s.status = error;
            } else if previous.is_some_and(|message| s.status.contains(&message)) {
                s.status.clear();
            }
        }
        Err(error) => {
            let message = format!(
                "{} ({error})",
                tr("Appearance changed for this session, but the preference could not be saved")
            );
            s.theme_save_error = Some(message);
            s.status = s.preference_save_error().unwrap_or_default();
        }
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

fn humanize_kind(kind: &ItemKind) -> String {
    let slug = kind.as_str();
    let mut out = String::with_capacity(slug.len() + 4);
    for (index, ch) in slug.chars().enumerate() {
        if ch.is_uppercase() && index > 0 {
            out.push(' ');
            out.push(ch);
        } else if index == 0 {
            out.push(ch.to_ascii_uppercase());
        } else {
            out.push(ch);
        }
    }
    out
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

fn attachment_badge(content_type: &str, is_web: bool) -> (&'static str, &'static str) {
    if is_web {
        return ("#4a5560", "W");
    }
    match content_type {
        "application/pdf" => ("#a53a5e", "P"),
        "application/epub+zip" => ("#3a6ea5", "E"),
        "text/html" => ("#5d4e8c", "S"),
        _ => ("#555555", "F"),
    }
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
    library_row: &LibraryRow,
    row_index: usize,
    design: &Design,
    columns: &[LibrarySortColumn],
    row_height: f32,
) -> El {
    let p = design.palette;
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
        p.selected
    } else if design.preset == LayoutPreset::Register && row_index % 2 == 1 {
        p.quiet
    } else {
        p.ground
    };
    let expanded = s.expanded_items.contains(&item.id);
    let item_id = item.id;
    let title = item.title();
    let mut row_content = row()
        .key(format!("item-{item_index}"))
        .role("row")
        .label(format!(
            "{}{}",
            title,
            if selected { ", selected" } else { "" }
        ))
        .w_full()
        .h(row_height)
        .pl(10.0 + library_row.depth as f32 * 16.0)
        .pr(10.0)
        .gap(8.0)
        .center_y()
        .hover(p.quiet)
        .border_sides([0.0, 0.0, 1.0, 0.0], p.rule)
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
    if fill != p.ground {
        row_content = row_content.fill(fill);
    }
    if selected {
        row_content = row_content.child(
            el().key(format!("item-selection-mark-{item_index}"))
                .absolute(0.0, 0.0)
                .w(2.0)
                .h_full()
                .fill(p.lead),
        );
    }
    if library_row.has_children {
        row_content = row_content.child(
            row()
                .key(format!("item-toggle-{item_index}"))
                .role("button")
                .label(tr("Toggle child rows"))
                .focusable(true)
                .focus_ring(2.0, 2.0, p.focus)
                .w(18.0)
                .h(20.0)
                .center()
                .radius(2.0)
                .hover(p.inset)
                .on_press(move |s: &mut State| {
                    if !s.expanded_items.remove(&item_id) {
                        s.expanded_items.insert(item_id);
                    }
                    persist_expanded_items(s);
                })
                .child(icon(
                    if expanded {
                        "chevron-down"
                    } else {
                        "chevron-right"
                    },
                    p.muted,
                    12.0,
                )),
        );
    } else {
        row_content = row_content.child(
            el().key(format!("item-spacer-{item_index}"))
                .w(18.0)
                .h(20.0),
        );
    }
    row_content = row_content.child(
        row()
            .key(format!("item-kind-badge-{item_index}"))
            .role("img")
            .label(humanize_kind(&item.kind))
            .w(16.0)
            .h(16.0)
            .center()
            .child(kind_icon(
                &item.kind,
                if selected { p.lead } else { p.muted },
            )),
    );
    let field_text = |field: &str, width: f32| {
        let value = item
            .fields
            .get(field)
            .map(|value| value.as_text().chars().take(40).collect::<String>())
            .unwrap_or_default();
        text(value)
            .font(design.body())
            .color(p.supporting)
            .w(width)
            .truncate()
    };
    for column in columns {
        row_content = match column {
            LibrarySortColumn::Title => row_content.child(
                text(title.clone())
                    .font(design.row_title())
                    .color(p.ink)
                    .grow(1.0)
                    .min_w(0.0)
                    .truncate(),
            ),
            LibrarySortColumn::Creator => row_content.child(
                text(creators.clone())
                    .font(design.body())
                    .color(p.supporting)
                    .w(table_column_width(*column, design).unwrap_or(150.0))
                    .truncate(),
            ),
            LibrarySortColumn::Date => row_content.child(
                text(date.clone())
                    .font(design.numeric())
                    .color(p.supporting)
                    .w(table_column_width(*column, design).unwrap_or(82.0)),
            ),
            LibrarySortColumn::Publication => row_content.child(
                text(publication.clone())
                    .font(design.body())
                    .color(p.supporting)
                    .w(table_column_width(*column, design).unwrap_or(154.0))
                    .truncate(),
            ),
            LibrarySortColumn::Doi => row_content.child(field_text(
                "doi",
                table_column_width(*column, design).unwrap_or(112.0),
            )),
            LibrarySortColumn::Url => row_content.child(field_text(
                "url",
                table_column_width(*column, design).unwrap_or(130.0),
            )),
            LibrarySortColumn::Added => row_content.child(
                text(item.created_at.chars().take(10).collect::<String>())
                    .font(design.numeric())
                    .color(p.supporting)
                    .w(table_column_width(*column, design).unwrap_or(88.0)),
            ),
            LibrarySortColumn::Modified => row_content.child(
                text(item.modified_at.chars().take(10).collect::<String>())
                    .font(design.numeric())
                    .color(p.supporting)
                    .w(table_column_width(*column, design).unwrap_or(88.0)),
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

fn column_picker_overlay(s: &State, design: &Design) -> El {
    if !s.column_picker_open {
        return el();
    }
    let p = design.palette;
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
                        .font(design.caption())
                        .color(p.ink),
                )
                .child(text(label).font(design.caption()).color(p.ink)),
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
                .fill(p.quiet)
                .border(1.0, p.rule)
                .children(entries),
        )
}

fn collection_context_menu_overlay(s: &State, design: &Design) -> El {
    let Some(menu) = s.collection_menu else {
        return el();
    };
    let p = design.palette;
    let entry = |key: &'static str, label: &'static str| {
        row()
            .key(key)
            .role("button")
            .label(label)
            .w_full()
            .h(28.0)
            .px(10.0)
            .center_y()
            .child(text(label).font(design.caption()).color(p.ink))
    };
    let entries: Vec<El> = vec![
        entry("collection-context-new", "New subcollection").on_press(
            |s: &mut State, tx: &mut Tx| {
                s.collection_menu = None;
                s.collection_name = TextEdit::default();
                s.feed_actions = None;
                s.tag_actions = None;
                s.sidebar_panel = Some(SidebarPanel::CollectionActions);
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
                s.feed_actions = None;
                s.tag_actions = None;
                s.sidebar_panel = Some(SidebarPanel::CollectionActions);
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
                .fill(p.quiet)
                .border(1.0, p.rule)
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

fn tag_context_menu_overlay(s: &State, design: &Design) -> El {
    let Some(menu) = s.tag_menu.as_ref() else {
        return el();
    };
    let p = design.palette;
    let entry = |key: &'static str, label: &'static str| {
        row()
            .key(key)
            .role("button")
            .label(label)
            .w_full()
            .h(28.0)
            .px(10.0)
            .center_y()
            .child(text(label).font(design.caption()).color(p.ink))
    };
    let rename_tag = menu.tag.clone();
    let delete_tag = menu.tag.clone();
    let entries: Vec<El> = vec![
        entry("tag-context-rename", "Rename tag").on_press(move |s: &mut State, tx: &mut Tx| {
            s.tag_menu = None;
            s.tag_renaming = Some((rename_tag.clone(), TextEdit::new(rename_tag.clone())));
            tx.focus("tag-rename-input", true);
        }),
        entry("tag-context-delete", "Delete tag").on_press(move |s: &mut State| {
            s.tag_menu = None;
            delete_tag_globally(s, &delete_tag);
        }),
    ];
    el().key("tag-context-layer")
        .w_full()
        .h_full()
        .absolute(0.0, 0.0)
        .on_press(|s: &mut State| {
            s.tag_menu = None;
        })
        .child(
            col()
                .key("tag-context-menu")
                .absolute(menu.x, menu.y)
                .w(170.0)
                .py(4.0)
                .radius(radius::SM)
                .fill(p.quiet)
                .border(1.0, p.rule)
                .children(entries),
        )
}

fn item_context_menu_overlay(s: &State, design: &Design) -> El {
    let Some(menu) = s.context_menu else {
        return el();
    };
    let Some(item) = s.items.get(menu.item_index) else {
        return el();
    };
    let p = design.palette;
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
            .child(text(label).font(design.caption()).color(p.ink))
    };
    let mut entries: Vec<El> = Vec::new();
    let openable = Store::open(s.db_path.clone()).ok().and_then(|store| {
        let mut kinds = Vec::new();
        if item.kind == ItemKind::Attachment {
            if let Ok(Some(attachment)) = store.attachment_by_item_id(item.id) {
                kinds.push(attachment.content_type);
            }
        }
        if let Ok(attachments) = store.attachments_for_item(item.id) {
            kinds.extend(
                attachments
                    .into_iter()
                    .map(|attachment| attachment.content_type),
            );
        }
        if kinds.iter().any(|kind| kind == "application/pdf") {
            Some("Open PDF")
        } else if kinds.iter().any(|kind| kind == "application/epub+zip") {
            Some("Open EPUB")
        } else if kinds.iter().any(|kind| kind == "text/html") {
            Some("Open snapshot")
        } else {
            None
        }
    });
    if let Some(open_label) = openable {
        entries.push(
            entry("context-open".into(), open_label.to_owned()).on_press(|s: &mut State| {
                s.context_menu = None;
                open_selected_reader(s);
            }),
        );
    }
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
        entries.push(
            entry(
                "context-delete-permanently".into(),
                "Delete permanently".to_owned(),
            )
            .on_press(|s: &mut State| {
                s.context_menu = None;
                delete_selected_item_permanently(s);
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
                .fill(p.quiet)
                .border(1.0, p.rule)
                .children(entries),
        )
}

fn feed_entry_detail_pane(s: &State, design: &Design) -> El {
    let p = design.palette;
    let mut pane = col()
        .key("details")
        .w_full()
        .h_full()
        .scroll(ScrollSpec {
            stick_bottom: false,
        })
        .padding(14.0)
        .gap(10.0)
        .fill(p.quiet)
        .border(1.0, p.rule);
    let Some(entry) = s
        .selected_feed_entry
        .and_then(|index| s.feed_entries.get(index))
    else {
        return pane.child(
            text(tr("Select a feed entry"))
                .font(design.body())
                .color(p.supporting),
        );
    };
    let converted = entry.item_id.is_some();
    let entry_index = s.selected_feed_entry.unwrap_or(0);
    pane = pane
        .child(
            text(entry.title.clone())
                .font(design.selected_title())
                .color(p.ink)
                .wrap(),
        )
        .child(
            text(entry.published.clone().unwrap_or_default())
                .font(design.numeric())
                .color(p.muted),
        );
    if let Some(url) = &entry.url {
        pane = pane.child(
            text(url.clone())
                .font(design.caption())
                .color(p.action)
                .truncate(),
        );
    }
    if !entry.summary.is_empty() {
        pane = pane.child(
            text(entry.summary.clone())
                .font(design.body())
                .color(p.supporting)
                .wrap(),
        );
    }
    pane.child(
        action_button(
            design,
            "feed-entry-convert",
            tr("Convert entry to library item"),
            if converted {
                "In library"
            } else {
                "Convert to item"
            },
            !converted,
        )
        .on_press(move |s: &mut State| convert_feed_entry(s, entry_index)),
    )
}

fn feed_entries_pane(s: &State, feed_index: usize, design: &Design) -> El {
    let p = design.palette;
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
                .focusable(true)
                .press_on_return()
                .focus_ring(2.0, 2.0, p.focus)
                .w_full()
                .min_h(36.0)
                .px(10.0)
                .gap(8.0)
                .center_y()
                .fill(if selected {
                    p.selected
                } else {
                    Color::TRANSPARENT
                })
                .border_sides([0.0, 0.0, 1.0, 0.0], p.rule)
                .hover(p.quiet)
                .on_press(move |s: &mut State| {
                    s.selected_feed_entry = Some(entry_index);
                    mark_feed_entry_read(s, entry_index);
                })
                .child(selection_mark(design, selected))
                .child(
                    text(title)
                        .font(if entry.read {
                            design.body()
                        } else {
                            design.label()
                        })
                        .color(if entry.read { p.supporting } else { p.ink })
                        .grow(1.0)
                        .truncate(),
                )
                .child(text(date).font(design.numeric()).color(p.muted)),
        );
    }
    if entry_count == 0 {
        entries_col = entries_col.child(
            el().key("feed-entries-empty")
                .w_full()
                .h(160.0)
                .center()
                .child(
                    text(tr("No entries; right-click the feed to refresh"))
                        .font(design.body())
                        .color(p.muted),
                ),
        );
    }
    col()
        .key("feed-pane")
        .grow(1.0)
        .shrink()
        .h_full()
        .fill(p.ground)
        .child(
            row()
                .key("feed-pane-header")
                .w_full()
                .min_h(40.0)
                .px(12.0)
                .center_y()
                .gap(6.0)
                .fill(p.quiet)
                .border_sides([0.0, 0.0, 1.0, 0.0], p.rule)
                .child(
                    text(feed_title)
                        .font(design.heading())
                        .color(p.ink)
                        .grow(1.0)
                        .truncate(),
                )
                .child(
                    quiet_button(
                        design,
                        "feed-enrich-toggle",
                        tr("Toggle feed metadata enrichment"),
                        tr("Enrich"),
                    )
                    .on_press(move |s: &mut State| toggle_feed_enrichment(s)),
                )
                .child(
                    quiet_button(
                        design,
                        "feed-mark-read",
                        tr("Mark all entries read"),
                        tr("Mark read"),
                    )
                    .on_press(move |s: &mut State| mark_all_feed_entries_read(s, feed_index)),
                )
                .child(
                    quiet_button(design, "feed-refresh", tr("Refresh feed"), tr("Refresh"))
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
        sidebar_open: true,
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
        sidebar_open: true,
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
            reader.primary.zoom.set(saved.zoom.clamp(0.25, 4.0));
            reader.primary.fit_mode = saved.fit_mode;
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
    let store = Store::open(s.db_path.clone());
    if item.kind == ItemKind::Attachment {
        let own = store
            .as_ref()
            .ok()
            .and_then(|store| store.attachment_by_item_id(item.id).ok().flatten());
        if let Some(attachment) = own {
            let fallback = attachment.parent_item_id.unwrap_or(item.id);
            if attachment.content_type == "application/pdf" {
                open_pdf_attachment_reader(s, &attachment, fallback);
            } else if attachment.content_type == "application/epub+zip" {
                open_ebook_reader(s, &attachment, fallback);
            } else if attachment.content_type == "text/html" {
                open_snapshot_reader(s, &attachment, fallback);
            } else {
                s.status = "This attachment type has no internal reader".to_owned();
            }
            return;
        }
    }
    let attachments = store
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

fn snapshot_web_attachment(s: &mut State, attachment: &Attachment) {
    let Some(parent_id) = attachment.parent_item_id else {
        s.status = "Only child attachments can be snapshotted".to_owned();
        return;
    };
    let url = attachment.path.clone();
    s.status = format!("Saving snapshot of {url}…");
    let result = studium_import::fetch_webpage(&url);
    let Ok((html, _meta)) = result else {
        s.status = format!("Could not fetch {url}");
        return;
    };
    let files_dir = s
        .db_path
        .parent()
        .map(|parent| parent.join("files"))
        .unwrap_or_else(|| std::path::PathBuf::from("files"));
    let snapshot_path = files_dir.join(format!("snapshot-{}.html", uuid::Uuid::now_v7()));
    if std::fs::create_dir_all(&files_dir)
        .and_then(|_| std::fs::write(&snapshot_path, &html))
        .is_err()
    {
        s.status = "Could not write the snapshot file".to_owned();
        return;
    }
    let Ok(mut store) = Store::open(s.db_path.clone()) else {
        s.status = "Could not open library".to_owned();
        return;
    };
    let Ok(Some(parent)) = store.item(parent_id) else {
        s.status = "Could not load the parent item".to_owned();
        return;
    };
    let title = format!("Snapshot of {}", attachment.title);
    match studium_import::persist_snapshot_attachment(&mut store, &parent, &snapshot_path, &title) {
        Ok((snapshot_item, _snapshot)) => {
            s.child_links.push(ChildItemLink {
                parent_item_id: parent_id,
                child_item_id: snapshot_item.id,
                kind: studium_core::ChildItemKind::Attachment,
            });
            s.items.push(snapshot_item);
            s.status = format!("Saved snapshot of {}", attachment.title);
        }
        Err(_) => {
            s.status = "Could not save the snapshot".to_owned();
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

fn continuous_display_width(_reader: &ReaderState) -> f32 {
    PDF_DISPLAY_WIDTH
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
    let current = s
        .reader
        .as_ref()
        .map(|reader| reader.active().zoom.get())
        .unwrap_or(1.0);
    set_reader_zoom_with_min(s, zoom, if current < 0.5 { 0.25 } else { 0.5 });
}

fn set_reader_zoom_with_min(s: &mut State, zoom: f32, min_zoom: f32) {
    let Some(reader) = s.reader.as_mut() else {
        return;
    };
    let pane_kind = reader.active_pane;
    let continuous = reader.scroll_mode == ReaderScrollMode::Continuous;
    let old_zoom = reader.active().zoom.get();
    let new_zoom = zoom.clamp(min_zoom, 4.0);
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
    pane.fit_mode = None;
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
    let scroll_key = if reader.secondary.is_some() {
        format!("pdf-pane-slot-{}", reader.active_pane.suffix())
    } else {
        "reader-viewport".to_owned()
    };
    if reader.scroll_mode != ReaderScrollMode::Continuous {
        if let Some(reader) = s.reader.as_mut() {
            if let Some(target) = reader.pending_zoom_anchor.take() {
                tx.scroll_to_y(&scroll_key, target);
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
                    let key = if reader.secondary.is_some() {
                        format!("pdf-pane-slot-{}", pane_kind.suffix())
                    } else {
                        "reader-viewport".to_owned()
                    };
                    tx.scroll_to_y(&key, target);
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
        let transformed = note_html_to_editor(&note.html, &mut s.note_editor.images);
        register_note_images(&s.note_editor.images);
        s.note_editor.body = TextEdit::from_html_with_color(&transformed);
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

fn set_ebook_annotation_color(s: &mut State, annotation_id: ItemId, color: &str) {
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
    s.pdf_tools.set_wakers(waker.clone());
    s.enrichment_results.set_waker(waker.clone());
    s.identifier_lookup_results.set_waker(waker.clone());
    s.pdf_import_results.set_waker(waker);
    bench_stamp("setup_done");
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

fn refit_reader_panes(s: &mut State) {
    let fit_updates = if let Some(reader) = s.reader.as_ref() {
        let mut updates = Vec::new();
        for pane_kind in [ReaderPane::Primary, ReaderPane::Secondary] {
            if pane_kind == ReaderPane::Secondary && reader.secondary.is_none() {
                continue;
            }
            let Some(fit_page) = reader.pane(pane_kind).fit_mode else {
                continue;
            };
            let Some(target) = reader_pane_fit_zoom_for(reader, pane_kind, fit_page) else {
                continue;
            };
            let current = reader.pane(pane_kind).zoom.get();
            if (target - current).abs() > 0.005 {
                updates.push((pane_kind, target.clamp(0.25, 4.0)));
            }
        }
        updates
    } else {
        Vec::new()
    };
    for (pane_kind, target) in fit_updates {
        if let Some(reader) = s.reader.as_mut() {
            let pane = reader.pane_mut(pane_kind);
            pane.zoom.set(target);
            pane.scroll_synced_page = None;
        }
        if s.reader.as_ref().map(|reader| reader.scroll_mode) == Some(ReaderScrollMode::Continuous)
        {
            request_continuous_fill(s);
        }
        request_pdf_page(s, pane_kind);
    }
}

fn poll(s: &mut State, _: f64, tx: &mut Tx) -> bool {
    refit_reader_panes(s);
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
    changed |= pdf_tools::poll_pdf_tools(s, tx);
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
            let Some(store) = open_store(s) else {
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
                    categories: entry.categories.clone(),
                    authors: entry.authors.clone(),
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
                    s.sidebar_panel = None;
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
    if feed_enrichment_enabled(s) {
        for (order, author) in entry.authors.iter().enumerate() {
            let mut parts = author.trim().split_whitespace().collect::<Vec<_>>();
            if parts.is_empty() {
                continue;
            }
            let last = parts.pop().unwrap_or_default();
            let first = parts.join(" ");
            item.creators.push(studium_core::Creator::person(
                first,
                last.to_string(),
                order as u32,
            ));
        }
        for category in &entry.categories {
            let _ = item.add_tag(category.clone());
        }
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
            let cleared = if let Some(reader) = s.reader.as_mut() {
                if reader.placing_text_annotation {
                    reader.placing_text_annotation = false;
                    true
                } else if reader.active_ink.is_some() {
                    reader.active_ink = None;
                    true
                } else if reader.active_image.is_some() {
                    reader.active_image = None;
                    true
                } else if reader.eraser_drag_active {
                    finish_eraser_drag(s, true);
                    true
                } else if reader.eraser_tool_active {
                    reader.eraser_tool_active = false;
                    true
                } else if reader.ink_tool_active {
                    reader.ink_tool_active = false;
                    true
                } else if reader.image_tool_active {
                    reader.image_tool_active = false;
                    true
                } else {
                    false
                }
            } else {
                false
            };
            if cleared {
                return true;
            }
            if s.reader_focus_mode {
                s.reader_focus_mode = false;
                return true;
            }
            return false;
        }
        _ => return false,
    }
    true
}

/// Item ids whose rendered rows (including the Fieldwork inline brief) intersect
/// the given container-local vertical span, accounting for the current scroll
/// offset. Uses the same row extent helper as virtual row layout.
fn rubber_band_item_ids(s: &State, design: &Design, start_y: f32, end_y: f32) -> BTreeSet<ItemId> {
    let scroll = s.library_scroll_offset.get();
    let top = start_y.min(end_y) + scroll;
    let bottom = start_y.max(end_y) + scroll;
    let mut row_top = 0.0_f32;
    let mut ids = BTreeSet::new();
    for row in library_visible_rows(s) {
        let row_bottom = row_top + library_row_height(s, design, &row);
        if row_bottom > top && row_top < bottom {
            if let Some(item) = s.items.get(row.item_index) {
                ids.insert(item.id);
            }
        }
        row_top = row_bottom;
    }
    ids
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
    if s.reader.is_some() || s.pdf_tools.open {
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
                s.status = selected_items(s.selection.len());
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
            if s.pdf_tools.open {
                CommandKeyAction::Ignored
            } else if s.reader.is_some() {
                CommandKeyAction::FocusReaderSearch
            } else {
                CommandKeyAction::FocusLibrarySearch
            }
        }
        Key::Command('w') if s.reader.is_some() || s.pdf_tools.open => {
            CommandKeyAction::CloseActiveTab
        }
        _ => CommandKeyAction::Ignored,
    }
}

/// Ctrl/Cmd+Tab cycles forward through library + document tabs, Shift reverses.
fn cycle_reader_tab(s: &mut State, backwards: bool, tx: &mut Tx) {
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
        tx.scroll_into_view(format!("tab-doc-{}", next - 1));
    }
}

/// Escape dismisses the topmost transient surface first: menus, context
/// menus, pickers and builders, then note editing auxiliaries. Returns true
/// when something was dismissed so the key does not fall through to the
/// reader or library handlers.
fn dismiss_transient_surface(s: &mut State) -> bool {
    if s.open_menu.is_some() {
        s.open_menu = None;
        return true;
    }
    if s.toolbar_menu.is_some() {
        s.toolbar_menu = None;
        return true;
    }
    if s.feed_actions.is_some() {
        s.feed_actions = None;
        return true;
    }
    if s.tag_actions.is_some() {
        s.tag_actions = None;
        return true;
    }
    if s.sidebar_panel.is_some() {
        s.sidebar_panel = None;
        return true;
    }
    if s.context_menu.is_some() {
        s.context_menu = None;
        return true;
    }
    if s.tag_menu.is_some() {
        s.tag_menu = None;
        return true;
    }
    if s.collection_menu.is_some() {
        s.collection_menu = None;
        return true;
    }
    if s.column_picker_open {
        s.column_picker_open = false;
        return true;
    }
    if s.advanced_picker_open.is_some() {
        s.advanced_picker_open = None;
        return true;
    }
    if s.advanced_builder_open {
        s.advanced_builder_open = false;
        return true;
    }
    if s.type_picker_open {
        s.type_picker_open = false;
        return true;
    }
    if s.note_editor.link_editing {
        s.note_editor.link_editing = false;
        return true;
    }
    if s.tag_renaming.is_some() {
        s.tag_renaming = None;
        return true;
    }
    if s.pdf_tools.overwrite_pending.is_some() {
        cancel_overwrite(s);
        return true;
    }
    if s.pdf_tools.picker_target.is_some() {
        s.pdf_tools.picker_target = None;
        return true;
    }
    false
}

fn on_key(s: &mut State, event: &KeyEvent, tx: &mut Tx) -> bool {
    if matches!(event.key, Key::Escape) && dismiss_transient_surface(s) {
        return true;
    }
    if event.mods.cmd {
        if matches!(event.key, Key::Tab) {
            cycle_reader_tab(s, event.mods.shift, tx);
            return true;
        }
        if let Key::Command('c') = event.key {
            if s.reader.is_none() && s.ebook.is_none() && !s.pdf_tools.open {
                copy_selected_citation(s, tx, event.mods.shift);
                return true;
            }
        }
        if let Key::Command('a') = event.key {
            if event.mods.shift {
                run_menu_command(s, tx, "view-advanced-search");
                return true;
            }
        }
        if let Key::Command('i') = event.key {
            if event.mods.shift {
                run_menu_command(s, tx, "file-import");
                return true;
            }
        }
        if let Key::Command('z') = event.key {
            if !s.pdf_tools.open {
                if event.mods.shift {
                    redo_last(s);
                } else {
                    undo_last(s);
                }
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
            if s.pdf_tools.open {
                close_pdf_tools(s);
                return true;
            }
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

static T_START: std::sync::OnceLock<std::time::Instant> = std::sync::OnceLock::new();

fn bench_stamp(label: &str) {
    if std::env::var("STUDIUM_BENCH_STARTUP").is_err() {
        return;
    }
    if let Some(t0) = T_START.get() {
        eprintln!("startup {} = {}ms", label, t0.elapsed().as_millis());
    }
}

fn main() {
    let _ = T_START.set(std::time::Instant::now());
    bench_stamp("main_entered");
    negotiate_system_locale();
    let restored = restore_window_geometry(&default_db_path());
    let size = restored
        .map(|(width, height, _)| (width, height))
        .unwrap_or((1180.0, 760.0));
    let maximized = restored.map(|(_, _, maximized)| maximized).unwrap_or(false);
    const FONTS: &[&[u8]] = &[
        include_bytes!("../assets/fonts/SourceSans3-Variable.ttf"),
        include_bytes!("../assets/fonts/Newsreader-Variable.ttf"),
        include_bytes!("../assets/fonts/IBMPlexSans-Variable.ttf"),
        include_bytes!("../assets/fonts/IBMPlexMono-Regular.ttf"),
        include_bytes!("../assets/fonts/IBMPlexMono-Medium.ttf"),
        include_bytes!("../assets/fonts/Archivo-Variable.ttf"),
    ];
    let mut app = rune::App::new(AppSpec::<State> {
        scenes: &[("default", |_| {})],
        setup: Some(setup),
        poll: Some(poll),
        on_key: Some(on_key),
        fonts: FONTS,
        families: ("Source Sans 3", "IBM Plex Mono"),
        ..AppSpec::new("Studium", size, State::default, view)
    })
    .on_window_geometry(on_window_geometry);
    if maximized {
        app = app.maximized(true);
    }
    bench_stamp("run_called");
    app.run();
}

#[cfg(test)]
mod tests;
