//! Native PDF Tools section: non-destructive copies built from the shared
//! `studium-pdf::tools` operations. Views never touch the database or write
//! files; document inspection, previews, image decoding and exports run on
//! background workers and report through `Latest` slots consumed by `poll`.

use super::*;
use crate::design::Design;
use std::borrow::Cow;
use std::path::{Component, Path, PathBuf};
use std::sync::Arc;
use studium_pdf::tools::{
    Cancellation, CompressOptions, DocumentInspection, ImagePageFit, ImageToPdfOptions,
    MergeSource, NormalizedInk, PageRange, PdfEncryption, PdfToolError, SignaturePlacement,
    SplitMode, StampAnchor, WatermarkSpec, add_watermark, compress_pdf, decode_signature_image,
    delete_pages, extract_pages, image_dimensions, image_page_layout, images_to_pdf, inspect_pdf,
    merge_pdfs, normalize_ink_strokes, parse_page_ranges, protect_pdf, reorder_pages, split_pdf,
    stamp_signature_image, stamp_signature_ink, validate_watermark,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum PdfToolKind {
    Pages,
    Split,
    Merge,
    Compress,
    Watermark,
    Signature,
    Images,
    Password,
}

impl PdfToolKind {
    pub(crate) const ALL: [PdfToolKind; 8] = [
        PdfToolKind::Pages,
        PdfToolKind::Split,
        PdfToolKind::Merge,
        PdfToolKind::Compress,
        PdfToolKind::Watermark,
        PdfToolKind::Signature,
        PdfToolKind::Images,
        PdfToolKind::Password,
    ];

    fn key(self) -> &'static str {
        match self {
            Self::Pages => "pages",
            Self::Split => "split",
            Self::Merge => "merge",
            Self::Compress => "compress",
            Self::Watermark => "watermark",
            Self::Signature => "signature",
            Self::Images => "images",
            Self::Password => "password",
        }
    }

    fn label(self) -> &'static str {
        match self {
            Self::Pages => tr("Pages"),
            Self::Split => tr("Split"),
            Self::Merge => tr("Merge"),
            Self::Compress => tr("Compress"),
            Self::Watermark => tr("Watermark"),
            Self::Signature => tr("Signature"),
            Self::Images => tr("Images to PDF"),
            Self::Password => tr("Password"),
        }
    }

    fn hint(self) -> &'static str {
        match self {
            Self::Pages => tr("Extract, delete or reorder pages"),
            Self::Split => tr("Break one PDF into separate copies"),
            Self::Merge => tr("Combine PDFs in a chosen order"),
            Self::Compress => tr("Shrink a copy without touching the original"),
            Self::Watermark => tr("Stamp text across selected pages"),
            Self::Signature => tr("Place a drawn or image signature"),
            Self::Images => tr("Turn images into a new PDF"),
            Self::Password => tr("Encrypt a new copy with a password"),
        }
    }

    fn icon(self) -> &'static str {
        match self {
            Self::Pages => "pages",
            Self::Split => "split",
            Self::Merge => "merge",
            Self::Compress => "compress",
            Self::Watermark => "watermark",
            Self::Signature => "signature",
            Self::Images => "image",
            Self::Password => "lock",
        }
    }

    fn needs_source(self) -> bool {
        !matches!(self, Self::Merge | Self::Images)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum PagesAction {
    Extract,
    Delete,
    Reorder,
}

impl PagesAction {
    fn key(self) -> &'static str {
        match self {
            Self::Extract => "extract",
            Self::Delete => "delete",
            Self::Reorder => "reorder",
        }
    }

    fn label(self) -> &'static str {
        match self {
            Self::Extract => tr("Extract"),
            Self::Delete => tr("Delete"),
            Self::Reorder => tr("Reorder"),
        }
    }

    fn caption(self) -> &'static str {
        match self {
            Self::Extract => tr("Keep only the pages you select, in their original order."),
            Self::Delete => tr("Remove the selected pages and keep every other page."),
            Self::Reorder => tr("Move pages with the arrow buttons in the page list."),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum SplitChoice {
    EveryPage,
    Ranges,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum WatermarkScope {
    All,
    Selected,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum SignatureMode {
    Image,
    Draw,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum SignatureScope {
    All,
    Selected,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum SignatureInkColor {
    Black,
    Blue,
}

impl SignatureInkColor {
    fn rgb(self) -> [f32; 3] {
        match self {
            Self::Black => [0.08, 0.08, 0.10],
            Self::Blue => [0.07, 0.14, 0.38],
        }
    }

    fn color(self) -> Color {
        match self {
            Self::Black => Color::srgb(0x14141A),
            Self::Blue => Color::srgb(0x122466),
        }
    }

    fn key(self) -> &'static str {
        match self {
            Self::Black => "black",
            Self::Blue => "blue",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum PickerTarget {
    Source,
    Merge,
}

#[derive(Debug, Clone, PartialEq)]
struct ToolSource {
    path: PathBuf,
    label: String,
    from_library: bool,
    loading: bool,
    inspection: Option<DocumentInspection>,
    inspection_error: Option<String>,
}

impl ToolSource {
    fn new(path: PathBuf, label: String, from_library: bool) -> Self {
        Self {
            path,
            label,
            from_library,
            loading: true,
            inspection: None,
            inspection_error: None,
        }
    }

    fn display_title(&self) -> String {
        if self.label.trim().is_empty() {
            file_name_of(&self.path)
        } else {
            self.label.clone()
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct LibraryPdf {
    title: String,
    path: PathBuf,
}

struct PreviewBitmap {
    path: PathBuf,
    page: u32,
    pixels: Pixels,
}

struct SignatureImagePreview {
    width: u32,
    height: u32,
    pixels: Pixels,
}

struct SignatureLoadedData {
    bytes: Arc<Vec<u8>>,
    width: u32,
    height: u32,
    rgba: Vec<u8>,
}

struct LoadedImageData {
    bytes: Arc<Vec<u8>>,
    display_width: u32,
    display_height: u32,
    preview_width: u32,
    preview_height: u32,
    rgba: Vec<u8>,
}

enum ImageEntryState {
    Pending,
    Ready {
        bytes: Arc<Vec<u8>>,
        display_width: u32,
        display_height: u32,
        preview: SignatureImagePreview,
    },
    Failed(String),
}

struct ImageEntry {
    path: PathBuf,
    state: ImageEntryState,
}

impl ImageEntry {
    fn label(&self) -> String {
        file_name_of(&self.path)
    }
}

struct RunningExport {
    id: u64,
    label: String,
    fingerprint: String,
    cancellation: Cancellation,
}

struct ExportedFileView {
    path: PathBuf,
    label: String,
    size_bytes: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ResultKind {
    Success,
    Notice,
    Error,
}

struct ExportResultView {
    tool: PdfToolKind,
    fingerprint: String,
    kind: ResultKind,
    headline: String,
    detail: String,
    outputs: Vec<ExportedFileView>,
}

pub(crate) struct PendingOverwrite {
    request: ExportRequest,
    fingerprint: String,
    label: String,
    existing: Vec<PathBuf>,
}

struct PlannedOutput {
    path: PathBuf,
}

struct ExportPlan {
    pending: bool,
    errors: Vec<String>,
    warnings: Vec<String>,
    lines: Vec<(String, String)>,
    export_label: String,
    outputs: Vec<PlannedOutput>,
    destination_preview: String,
    fingerprint: String,
    request: Option<ExportRequest>,
}

struct SplitTarget {
    path: PathBuf,
    suffix: String,
    label: String,
}

enum ExportRequest {
    Extract {
        input: PathBuf,
        pages: Vec<u32>,
        output: PathBuf,
    },
    Delete {
        input: PathBuf,
        pages: Vec<u32>,
        output: PathBuf,
    },
    Reorder {
        input: PathBuf,
        order: Vec<u32>,
        output: PathBuf,
    },
    Split {
        input: PathBuf,
        mode: SplitMode,
        targets: Vec<SplitTarget>,
    },
    Merge {
        sources: Vec<PathBuf>,
        output: PathBuf,
    },
    Compress {
        input: PathBuf,
        output: PathBuf,
        options: CompressOptions,
    },
    Watermark {
        input: PathBuf,
        output: PathBuf,
        pages: Vec<u32>,
        spec: WatermarkSpec,
    },
    SignatureImage {
        input: PathBuf,
        output: PathBuf,
        pages: Vec<u32>,
        bytes: Arc<Vec<u8>>,
        remove_white: bool,
        placement: SignaturePlacement,
    },
    SignatureInk {
        input: PathBuf,
        output: PathBuf,
        pages: Vec<u32>,
        ink: NormalizedInk,
        color: [f32; 3],
        placement: SignaturePlacement,
    },
    Images {
        images: Vec<Arc<Vec<u8>>>,
        output: PathBuf,
        options: ImageToPdfOptions,
    },
    Password {
        input: PathBuf,
        output: PathBuf,
        password: String,
        encryption: PdfEncryption,
    },
}

struct PreparedOutput {
    path: PathBuf,
    label: String,
    bytes: Vec<u8>,
}

struct ExportedFile {
    path: PathBuf,
    label: String,
    size_bytes: u64,
}

struct ExportSuccess {
    kind: ResultKind,
    headline: String,
    detail: String,
    outputs: Vec<ExportedFile>,
    clear_password: bool,
}

pub(crate) struct PdfToolsState {
    pub(crate) open: bool,
    tool: PdfToolKind,
    library_pdfs: Vec<LibraryPdf>,
    pub(crate) picker_target: Option<PickerTarget>,
    sources: Vec<ToolSource>,
    active_source: Option<usize>,
    selected_pages: BTreeSet<u32>,
    reorder: Vec<u32>,
    preview_page: u32,
    preview_key_requested: Option<(PathBuf, u32)>,
    preview_loading: bool,
    preview_results: Latest<(PathBuf, u32, Result<PdfPageImage, String>)>,
    preview_bitmap: Option<PreviewBitmap>,
    preview_error: Option<String>,
    inspect_results: Latest<(PathBuf, Result<DocumentInspection, String>)>,
    pages_action: PagesAction,
    split_choice: SplitChoice,
    split_ranges: TextEdit,
    merge_sources: Vec<ToolSource>,
    merge_inspect_results: Latest<Vec<(PathBuf, Result<DocumentInspection, String>)>>,
    merge_inspections_pending: bool,
    compress_reduce_images: bool,
    compress_max_edge: u32,
    compress_jpeg_quality: u8,
    watermark_text: TextEdit,
    watermark_size_pt: f32,
    watermark_opacity: f32,
    watermark_angle_deg: f32,
    watermark_scope: WatermarkScope,
    signature_mode: SignatureMode,
    signature_path: Option<PathBuf>,
    signature_bytes: Option<Arc<Vec<u8>>>,
    signature_preview: Option<SignatureImagePreview>,
    signature_loading: bool,
    signature_error: Option<String>,
    signature_key_requested: Option<(PathBuf, bool)>,
    signature_preview_results: Latest<(PathBuf, bool, Result<SignatureLoadedData, String>)>,
    signature_remove_white: bool,
    signature_raw_paths: Vec<Vec<[f32; 2]>>,
    signature_pad_aspect: f32,
    signature_anchor: StampAnchor,
    signature_width_fraction: f32,
    signature_scope: SignatureScope,
    signature_ink_color: SignatureInkColor,
    images: Vec<ImageEntry>,
    images_loading: bool,
    images_load_results: Latest<Vec<(PathBuf, Result<LoadedImageData, String>)>>,
    images_preview_index: usize,
    images_fit: ImagePageFit,
    images_dpi: f32,
    images_margin_pt: f32,
    password: TextEdit,
    password_confirm: TextEdit,
    password_encryption: PdfEncryption,
    output_dir: Option<PathBuf>,
    output_dir_user_set: bool,
    output_name: TextEdit,
    last_default_name: String,
    pub(crate) overwrite_pending: Option<PendingOverwrite>,
    running: Option<RunningExport>,
    export_results: Latest<(u64, Result<ExportSuccess, PdfToolError>)>,
    result: Option<ExportResultView>,
    notice: Option<(String, String)>,
    job_counter: u64,
    waker: Option<rune::Waker>,
}

impl PdfToolsState {
    pub(crate) fn default_state() -> Self {
        Self {
            open: false,
            tool: PdfToolKind::Pages,
            library_pdfs: Vec::new(),
            picker_target: None,
            sources: Vec::new(),
            active_source: None,
            selected_pages: BTreeSet::new(),
            reorder: Vec::new(),
            preview_page: 0,
            preview_key_requested: None,
            preview_loading: false,
            preview_results: Latest::default(),
            preview_bitmap: None,
            preview_error: None,
            inspect_results: Latest::default(),
            pages_action: PagesAction::Extract,
            split_choice: SplitChoice::EveryPage,
            split_ranges: TextEdit::default(),
            merge_sources: Vec::new(),
            merge_inspect_results: Latest::default(),
            merge_inspections_pending: false,
            compress_reduce_images: false,
            compress_max_edge: 1600,
            compress_jpeg_quality: 82,
            watermark_text: TextEdit::new("DRAFT"),
            watermark_size_pt: 52.0,
            watermark_opacity: 0.14,
            watermark_angle_deg: 45.0,
            watermark_scope: WatermarkScope::All,
            signature_mode: SignatureMode::Image,
            signature_path: None,
            signature_bytes: None,
            signature_preview: None,
            signature_loading: false,
            signature_error: None,
            signature_key_requested: None,
            signature_preview_results: Latest::default(),
            signature_remove_white: true,
            signature_raw_paths: Vec::new(),
            signature_pad_aspect: 2.6,
            signature_anchor: StampAnchor::BottomRight,
            signature_width_fraction: 0.28,
            signature_scope: SignatureScope::All,
            signature_ink_color: SignatureInkColor::Black,
            images: Vec::new(),
            images_loading: false,
            images_load_results: Latest::default(),
            images_preview_index: 0,
            images_fit: ImagePageFit::ImageSize,
            images_dpi: 150.0,
            images_margin_pt: 24.0,
            password: TextEdit::default(),
            password_confirm: TextEdit::default(),
            password_encryption: PdfEncryption::Aes256,
            output_dir: None,
            output_dir_user_set: false,
            output_name: TextEdit::default(),
            last_default_name: String::new(),
            overwrite_pending: None,
            running: None,
            export_results: Latest::default(),
            result: None,
            notice: None,
            job_counter: 0,
            waker: None,
        }
    }

    pub(crate) fn set_wakers(&mut self, waker: rune::Waker) {
        self.waker = Some(waker.clone());
        self.inspect_results.set_waker(waker.clone());
        self.merge_inspect_results.set_waker(waker.clone());
        self.preview_results.set_waker(waker.clone());
        self.signature_preview_results.set_waker(waker.clone());
        self.images_load_results.set_waker(waker.clone());
        self.export_results.set_waker(waker);
    }

    fn active_source(&self) -> Option<&ToolSource> {
        self.active_source.and_then(|index| self.sources.get(index))
    }

    fn usable_inspection<'a>(&self, source: &'a ToolSource) -> Option<&'a DocumentInspection> {
        source
            .inspection
            .as_ref()
            .filter(|inspection| inspection.blocking_error().is_none())
    }

    fn source_ready(&self) -> Option<(&ToolSource, &DocumentInspection)> {
        let source = self.active_source()?;
        let inspection = self.usable_inspection(source)?;
        Some((source, inspection))
    }
}

fn file_name_of(path: &Path) -> String {
    path.file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .filter(|name| !name.trim().is_empty())
        .unwrap_or_else(|| "document.pdf".to_owned())
}

fn source_stem(path: &Path) -> String {
    path.file_stem()
        .map(|stem| stem.to_string_lossy().into_owned())
        .filter(|stem| !stem.trim().is_empty())
        .unwrap_or_else(|| "document".to_owned())
}

fn format_file_size(bytes: u64) -> String {
    if bytes < 1024 {
        format!("{bytes} B")
    } else if bytes < 1024 * 1024 {
        format!("{} KB", (bytes as f64 / 1024.0).round() as u64)
    } else {
        format!("{:.1} MB", bytes as f64 / (1024.0 * 1024.0))
    }
}

fn format_page_list(pages: &[u32]) -> String {
    let mut sorted: Vec<u32> = pages.to_vec();
    sorted.sort_unstable();
    sorted.dedup();
    if sorted.is_empty() {
        return "No pages".to_owned();
    }
    let mut parts = Vec::new();
    let mut start = sorted[0];
    let mut previous = start;
    for &page in sorted.iter().skip(1) {
        if page == previous + 1 {
            previous = page;
            continue;
        }
        parts.push(range_label(start, previous));
        start = page;
        previous = page;
    }
    parts.push(range_label(start, previous));
    let prefix = if sorted.len() == 1 { "Page " } else { "Pages " };
    format!("{prefix}{}", parts.join(", "))
}

fn range_label(start: u32, end: u32) -> String {
    if start == end {
        format!("{}", start + 1)
    } else {
        format!("{}–{}", start + 1, end + 1)
    }
}

fn clean_stem(raw: &str, fallback: &str) -> String {
    let source = if raw.trim().is_empty() {
        fallback
    } else {
        raw.trim()
    };
    let lower = source.to_ascii_lowercase();
    let mut stem = if lower.ends_with(".pdf") {
        source[..source.len() - 4].to_owned()
    } else {
        source.to_owned()
    };
    stem = stem.chars().map(|c| c as char).collect();
    let mut cleaned = String::with_capacity(stem.len());
    for ch in stem.chars() {
        let mapped = match ch {
            '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|' => '-',
            c if c.is_control() => '-',
            c => c,
        };
        if mapped == '-' && cleaned.ends_with('-') {
            continue;
        }
        cleaned.push(mapped);
    }
    let mut cleaned = cleaned.trim().trim_matches('.').trim().to_owned();
    while cleaned.ends_with('.') || cleaned.ends_with(' ') {
        cleaned.pop();
    }
    if cleaned.is_empty() {
        let fallback_clean = fallback
            .chars()
            .filter(|c| c.is_ascii_alphanumeric() || *c == '-' || *c == '_')
            .collect::<String>();
        cleaned = if fallback_clean.trim().is_empty() {
            "document".to_owned()
        } else {
            fallback_clean
        };
    }
    let upper = cleaned.to_ascii_uppercase();
    let base = upper.split('.').next().unwrap_or("");
    let reserved = matches!(base, "CON" | "PRN" | "AUX" | "NUL")
        || (base.len() == 4
            && (base.starts_with("COM") || base.starts_with("LPT"))
            && base
                .as_bytes()
                .get(3)
                .is_some_and(|b| b.is_ascii_digit() && *b != b'0'));
    if reserved {
        cleaned.insert(0, '_');
    }
    if cleaned.len() > 110 {
        let mut end = 110;
        while end > 0 && !cleaned.is_char_boundary(end) {
            end -= 1;
        }
        cleaned.truncate(end);
        cleaned = cleaned.trim_end_matches([' ', '.']).to_owned();
    }
    if cleaned.is_empty() {
        "document".to_owned()
    } else {
        cleaned
    }
}

fn sanitize_output_name(raw: &str, fallback_stem: &str) -> String {
    format!("{}.pdf", clean_stem(raw, fallback_stem))
}

fn normalize_for_compare(path: &Path) -> PathBuf {
    let absolute = if path.is_absolute() {
        path.to_path_buf()
    } else {
        std::env::current_dir()
            .unwrap_or_else(|_| PathBuf::from("."))
            .join(path)
    };
    let mut out = PathBuf::new();
    for component in absolute.components() {
        match component {
            Component::CurDir => {}
            Component::ParentDir => {
                out.pop();
            }
            other => out.push(other.as_os_str()),
        }
    }
    if let Ok(canonical) = std::fs::canonicalize(&out) {
        return canonical;
    }
    if let (Some(parent), Some(name)) = (out.parent(), out.file_name()) {
        if let Ok(canonical_parent) = std::fs::canonicalize(parent) {
            return canonical_parent.join(name);
        }
    }
    out
}

fn same_path(a: &Path, b: &Path) -> bool {
    let a = normalize_for_compare(a);
    let b = normalize_for_compare(b);
    if cfg!(windows) {
        a.to_string_lossy().to_lowercase() == b.to_string_lossy().to_lowercase()
    } else {
        a == b
    }
}

fn default_output_dir(s: &PdfToolsState) -> Option<PathBuf> {
    let downloadable = || {
        let home = std::env::var_os("HOME").map(PathBuf::from);
        home.as_ref()
            .map(|home| home.join("Downloads"))
            .filter(|dir| dir.is_dir())
            .or(home)
    };
    match s.tool {
        PdfToolKind::Merge => s
            .merge_sources
            .first()
            .and_then(|source| source.path.parent().map(Path::to_path_buf))
            .or_else(downloadable),
        PdfToolKind::Images => s
            .images
            .first()
            .and_then(|entry| entry.path.parent().map(Path::to_path_buf))
            .or_else(downloadable),
        _ => s
            .active_source()
            .and_then(|source| source.path.parent().map(Path::to_path_buf))
            .or_else(downloadable),
    }
}

fn suggested_default_name(s: &PdfToolsState) -> String {
    match s.tool {
        PdfToolKind::Pages => {
            let suffix = match s.pages_action {
                PagesAction::Extract => "extract",
                PagesAction::Delete => "removed",
                PagesAction::Reorder => "reordered",
            };
            let fallback = format!("document-{suffix}");
            let raw = s
                .active_source()
                .map(|source| format!("{}-{suffix}.pdf", source_stem(&source.path)))
                .unwrap_or_else(|| format!("{fallback}.pdf"));
            sanitize_output_name(&raw, &fallback)
        }
        PdfToolKind::Split => {
            let raw = s
                .active_source()
                .map(|source| format!("{}-split.pdf", source_stem(&source.path)))
                .unwrap_or_else(|| "document-split.pdf".to_owned());
            sanitize_output_name(&raw, "document-split")
        }
        PdfToolKind::Merge => {
            let raw = s
                .merge_sources
                .first()
                .map(|source| format!("{}-merged.pdf", source_stem(&source.path)))
                .unwrap_or_else(|| "merged.pdf".to_owned());
            sanitize_output_name(&raw, "merged")
        }
        PdfToolKind::Compress => {
            let raw = s
                .active_source()
                .map(|source| format!("{}-compressed.pdf", source_stem(&source.path)))
                .unwrap_or_else(|| "document-compressed.pdf".to_owned());
            sanitize_output_name(&raw, "document-compressed")
        }
        PdfToolKind::Watermark => {
            let raw = s
                .active_source()
                .map(|source| format!("{}-watermarked.pdf", source_stem(&source.path)))
                .unwrap_or_else(|| "document-watermarked.pdf".to_owned());
            sanitize_output_name(&raw, "document-watermarked")
        }
        PdfToolKind::Signature => {
            let raw = s
                .active_source()
                .map(|source| format!("{}-signed.pdf", source_stem(&source.path)))
                .unwrap_or_else(|| "document-signed.pdf".to_owned());
            sanitize_output_name(&raw, "document-signed")
        }
        PdfToolKind::Images => {
            let first = s
                .images
                .first()
                .map(|entry| source_stem(&entry.path))
                .unwrap_or_else(|| "images".to_owned());
            let raw = if s.images.len() > 1 {
                format!("{first}-images.pdf")
            } else {
                format!("{first}.pdf")
            };
            sanitize_output_name(&raw, "images")
        }
        PdfToolKind::Password => {
            let raw = s
                .active_source()
                .map(|source| format!("{}-protected.pdf", source_stem(&source.path)))
                .unwrap_or_else(|| "document-protected.pdf".to_owned());
            sanitize_output_name(&raw, "document-protected")
        }
    }
}

fn sync_default_output_name(s: &mut State) {
    let hint = suggested_default_name(&s.pdf_tools);
    let current = s.pdf_tools.output_name.text.clone();
    if current.trim().is_empty() || current == s.pdf_tools.last_default_name {
        s.pdf_tools.output_name = TextEdit::new(hint.clone());
    }
    s.pdf_tools.last_default_name = hint;
}

pub(crate) fn refresh_library_pdfs(s: &mut State) {
    let mut pdfs = Vec::new();
    if let Ok(store) = Store::open(s.db_path.clone()) {
        for item in &s.items {
            if item.kind != ItemKind::Attachment {
                continue;
            }
            let Ok(Some(attachment)) = store.attachment_by_item_id(item.id) else {
                continue;
            };
            let path = PathBuf::from(&attachment.path);
            let is_pdf = attachment
                .content_type
                .eq_ignore_ascii_case("application/pdf")
                || path
                    .extension()
                    .and_then(|ext| ext.to_str())
                    .is_some_and(|ext| ext.eq_ignore_ascii_case("pdf"));
            if is_pdf && path.is_file() {
                let title = if attachment.title.trim().is_empty() {
                    file_name_of(&path)
                } else {
                    attachment.title.clone()
                };
                pdfs.push(LibraryPdf { title, path });
            }
        }
    }
    pdfs.sort_by(|a, b| a.title.to_lowercase().cmp(&b.title.to_lowercase()));
    pdfs.dedup_by(|a, b| a.path == b.path);
    s.pdf_tools.library_pdfs = pdfs;
}

pub(crate) fn open_pdf_tools(s: &mut State) {
    if !s.pdf_tools.open {
        s.pdf_tools.open = true;
        s.pdf_tools.picker_target = None;
        refresh_library_pdfs(s);
    }
    s.status = tr("PDF Tools").to_owned();
}

pub(crate) fn close_pdf_tools(s: &mut State) {
    if !s.pdf_tools.open {
        return;
    }
    if let Some(running) = s.pdf_tools.running.as_ref() {
        running.cancellation.cancel();
    }
    let waker = s.pdf_tools.waker.clone();
    let mut fresh = PdfToolsState::default_state();
    if let Some(waker) = waker {
        fresh.set_wakers(waker);
    }
    s.pdf_tools = fresh;
}

fn reset_source_view(s: &mut State) {
    let tools = &mut s.pdf_tools;
    tools.selected_pages.clear();
    tools.reorder.clear();
    tools.preview_page = 0;
    tools.preview_key_requested = None;
    tools.preview_loading = false;
    tools.preview_bitmap = None;
    tools.preview_error = None;
    sync_default_output_name(s);
}

fn select_tool(s: &mut State, tool: PdfToolKind) {
    if s.pdf_tools.tool == tool {
        return;
    }
    s.pdf_tools.tool = tool;
    s.pdf_tools.picker_target = None;
    s.pdf_tools.preview_key_requested = None;
    s.pdf_tools.preview_loading = false;
    s.pdf_tools.preview_bitmap = None;
    s.pdf_tools.preview_error = None;
    if tool == PdfToolKind::Pages && s.pdf_tools.reorder.is_empty() {
        if let Some(inspection) = s.pdf_tools.source_ready().map(|(_, inspection)| inspection) {
            s.pdf_tools.reorder = (0..inspection.page_count).collect();
        }
    }
    sync_default_output_name(s);
}

fn select_source_index(s: &mut State, index: usize) {
    if s.pdf_tools.running.is_some() {
        return;
    }
    if s.pdf_tools.sources.get(index).is_none() {
        return;
    }
    s.pdf_tools.active_source = Some(index);
    s.pdf_tools.picker_target = None;
    reset_source_view(s);
    if s.pdf_tools.sources[index].inspection.is_none()
        && s.pdf_tools.sources[index].inspection_error.is_none()
    {
        s.pdf_tools.sources[index].loading = true;
        let path = s.pdf_tools.sources[index].path.clone();
        request_source_inspection(s, path);
    }
    if let Some(inspection) = s.pdf_tools.source_ready().map(|(_, i)| i.clone()) {
        if s.pdf_tools.tool == PdfToolKind::Pages {
            s.pdf_tools.reorder = (0..inspection.page_count).collect();
        }
    }
    s.status = format!("Source: {}", s.pdf_tools.sources[index].display_title());
}

fn request_source_inspection(s: &mut State, path: PathBuf) {
    s.pdf_tools
        .inspect_results
        .request(path.clone(), move |path| {
            let result = inspect_pdf(&path).map_err(|error| error.to_string());
            (path, result)
        });
}

fn add_source_path(s: &mut State, path: PathBuf, label: String, from_library: bool) {
    if s.pdf_tools.running.is_some() {
        return;
    }
    if let Some(index) = s
        .pdf_tools
        .sources
        .iter()
        .position(|source| same_path(&source.path, &path))
    {
        select_source_index(s, index);
        return;
    }
    s.pdf_tools
        .sources
        .push(ToolSource::new(path.clone(), label, from_library));
    let index = s.pdf_tools.sources.len() - 1;
    s.pdf_tools.active_source = Some(index);
    s.pdf_tools.picker_target = None;
    reset_source_view(s);
    request_source_inspection(s, path);
    s.status = format!("Reading {}", s.pdf_tools.sources[index].display_title());
}

fn toggle_picker(s: &mut State, target: PickerTarget) {
    if s.pdf_tools.running.is_some() {
        return;
    }
    if s.pdf_tools.picker_target == Some(target) {
        s.pdf_tools.picker_target = None;
    } else {
        s.pdf_tools.picker_target = Some(target);
        refresh_library_pdfs(s);
    }
}

fn pick_library_pdf(s: &mut State, index: usize) {
    let Some(item) = s.pdf_tools.library_pdfs.get(index).cloned() else {
        return;
    };
    if s.pdf_tools.tool == PdfToolKind::Merge {
        add_merge_path(s, item.path, item.title, true);
        s.pdf_tools.picker_target = None;
    } else {
        add_source_path(s, item.path, item.title, true);
    }
}

fn merge_signature_key(sources: &[ToolSource]) -> String {
    sources
        .iter()
        .map(|source| source.path.to_string_lossy().into_owned())
        .collect::<Vec<_>>()
        .join("\u{1f}")
}

fn add_merge_path(s: &mut State, path: PathBuf, label: String, from_library: bool) {
    if s.pdf_tools.running.is_some() {
        return;
    }
    s.pdf_tools
        .merge_sources
        .push(ToolSource::new(path.clone(), label, from_library));
    request_merge_inspections(s);
    if s.pdf_tools.tool == PdfToolKind::Merge {
        sync_default_output_name(s);
    }
    s.status = format!(
        "Added {} to merge",
        s.pdf_tools
            .merge_sources
            .last()
            .map(|s| s.display_title())
            .unwrap_or_default()
    );
}

fn request_merge_inspections(s: &mut State) {
    let mut unique: Vec<PathBuf> = Vec::new();
    for source in &mut s.pdf_tools.merge_sources {
        if source.inspection.is_none() && source.inspection_error.is_none() {
            source.loading = true;
            if !unique
                .iter()
                .any(|existing| same_path(existing, &source.path))
            {
                unique.push(source.path.clone());
            }
        }
    }
    if unique.is_empty() {
        s.pdf_tools.merge_inspections_pending = false;
        return;
    }
    s.pdf_tools.merge_inspections_pending = true;
    s.pdf_tools.merge_inspect_results.request(unique, |paths| {
        paths
            .into_iter()
            .map(|path| {
                let result = inspect_pdf(&path).map_err(|error| error.to_string());
                (path, result)
            })
            .collect()
    });
}

fn move_merge_source(s: &mut State, index: usize, direction: i32) {
    if s.pdf_tools.running.is_some() {
        return;
    }
    let len = s.pdf_tools.merge_sources.len();
    let Some(target) = index
        .checked_add_signed(direction as isize)
        .filter(|t| *t < len)
    else {
        return;
    };
    s.pdf_tools.merge_sources.swap(index, target);
    sync_default_output_name(s);
}

fn remove_merge_source(s: &mut State, index: usize) {
    if s.pdf_tools.running.is_some() || index >= s.pdf_tools.merge_sources.len() {
        return;
    }
    s.pdf_tools.merge_sources.remove(index);
    sync_default_output_name(s);
    if s.pdf_tools.merge_sources.is_empty() {
        s.pdf_tools.merge_inspections_pending = false;
    }
}

fn preview_page(s: &mut State, page: u32) {
    s.pdf_tools.preview_page = page;
}

fn toggle_page(s: &mut State, page: u32) {
    if s.pdf_tools.running.is_some() {
        return;
    }
    if !s.pdf_tools.selected_pages.remove(&page) {
        s.pdf_tools.selected_pages.insert(page);
    }
    s.pdf_tools.preview_page = page;
}

fn select_all_pages(s: &mut State) {
    if s.pdf_tools.running.is_some() {
        return;
    }
    let Some(page_count) = s
        .pdf_tools
        .source_ready()
        .map(|(_, inspection)| inspection.page_count)
    else {
        return;
    };
    s.pdf_tools.selected_pages = (0..page_count).collect();
}

fn clear_page_selection(s: &mut State) {
    if s.pdf_tools.running.is_some() {
        return;
    }
    s.pdf_tools.selected_pages.clear();
}

fn move_page_in_order(s: &mut State, page: u32, direction: i32) {
    if s.pdf_tools.running.is_some() {
        return;
    }
    let Some(index) = s.pdf_tools.reorder.iter().position(|p| *p == page) else {
        return;
    };
    let len = s.pdf_tools.reorder.len();
    let Some(target) = index
        .checked_add_signed(direction as isize)
        .filter(|t| *t < len)
    else {
        return;
    };
    s.pdf_tools.reorder.swap(index, target);
    s.pdf_tools.preview_page = page;
}

fn set_pages_action(s: &mut State, action: PagesAction) {
    if s.pdf_tools.running.is_some() {
        return;
    }
    s.pdf_tools.pages_action = action;
    sync_default_output_name(s);
}

fn set_split_choice(s: &mut State, choice: SplitChoice) {
    if s.pdf_tools.running.is_some() {
        return;
    }
    s.pdf_tools.split_choice = choice;
}

fn set_watermark_scope(s: &mut State, scope: WatermarkScope) {
    if s.pdf_tools.running.is_some() {
        return;
    }
    s.pdf_tools.watermark_scope = scope;
}

fn set_signature_scope(s: &mut State, scope: SignatureScope) {
    if s.pdf_tools.running.is_some() {
        return;
    }
    s.pdf_tools.signature_scope = scope;
}

fn start_signature_load(s: &mut State, path: PathBuf) {
    let remove_white = s.pdf_tools.signature_remove_white;
    if s.pdf_tools.signature_key_requested == Some((path.clone(), remove_white)) {
        return;
    }
    s.pdf_tools.signature_key_requested = Some((path.clone(), remove_white));
    s.pdf_tools.signature_loading = true;
    s.pdf_tools.signature_error = None;
    s.pdf_tools.signature_preview_results.request(
        (path.clone(), remove_white),
        move |(path, remove_white)| {
            let result = (|| -> Result<SignatureLoadedData, String> {
                let bytes = std::fs::read(&path)
                    .map_err(|error| format!("Could not read {}: {error}", file_name_of(&path)))?;
                let decoded = decode_signature_image(&bytes, remove_white, 1600)
                    .map_err(|error| error.to_string())?;
                Ok(SignatureLoadedData {
                    bytes: Arc::new(bytes),
                    width: decoded.width,
                    height: decoded.height,
                    rgba: decoded.rgba,
                })
            })();
            (path, remove_white, result)
        },
    );
}

fn choose_signature_image(s: &mut State, path: PathBuf) {
    if s.pdf_tools.running.is_some() {
        return;
    }
    s.pdf_tools.signature_path = Some(path.clone());
    s.pdf_tools.signature_bytes = None;
    s.pdf_tools.signature_preview = None;
    s.pdf_tools.signature_key_requested = None;
    s.pdf_tools.signature_error = None;
    start_signature_load(s, path);
}

fn remove_signature_image(s: &mut State) {
    if s.pdf_tools.running.is_some() {
        return;
    }
    s.pdf_tools.signature_path = None;
    s.pdf_tools.signature_bytes = None;
    s.pdf_tools.signature_preview = None;
    s.pdf_tools.signature_loading = false;
    s.pdf_tools.signature_error = None;
    s.pdf_tools.signature_key_requested = None;
    sync_default_output_name(s);
}

fn toggle_signature_white_removal(s: &mut State) {
    if s.pdf_tools.running.is_some() {
        return;
    }
    s.pdf_tools.signature_remove_white = !s.pdf_tools.signature_remove_white;
    if let Some(path) = s.pdf_tools.signature_path.clone() {
        let remove_white = s.pdf_tools.signature_remove_white;
        s.pdf_tools.signature_key_requested = Some((path.clone(), remove_white));
        s.pdf_tools.signature_loading = true;
        s.pdf_tools.signature_error = None;
        s.pdf_tools.signature_preview_results.request(
            (path.clone(), remove_white),
            move |(path, remove_white)| {
                let result = (|| -> Result<SignatureLoadedData, String> {
                    let bytes = match std::fs::read(&path) {
                        Ok(bytes) => bytes,
                        Err(error) => {
                            return Err(format!("Could not read {}: {error}", file_name_of(&path)));
                        }
                    };
                    let decoded = decode_signature_image(&bytes, remove_white, 1600)
                        .map_err(|error| error.to_string())?;
                    Ok(SignatureLoadedData {
                        bytes: Arc::new(bytes),
                        width: decoded.width,
                        height: decoded.height,
                        rgba: decoded.rgba,
                    })
                })();
                (path, remove_white, result)
            },
        );
    }
}

fn clear_signature_ink(s: &mut State) {
    if s.pdf_tools.running.is_some() {
        return;
    }
    s.pdf_tools.signature_raw_paths.clear();
}

fn signature_drag(s: &mut State, drag: &mut Drag, _tx: &mut Tx) {
    if s.pdf_tools.running.is_some() || s.pdf_tools.signature_mode != SignatureMode::Draw {
        return;
    }
    let width = drag.w.max(1.0);
    let height = drag.h.max(1.0);
    let point = [
        (drag.x / width).clamp(0.0, 1.0),
        (drag.y / height).clamp(0.0, 1.0),
    ];
    match drag.phase {
        Phase::Down => {
            s.pdf_tools.signature_pad_aspect = (width / height).clamp(0.5, 6.0);
            s.pdf_tools.signature_raw_paths.push(vec![point]);
        }
        Phase::Move => {
            if let Some(path) = s.pdf_tools.signature_raw_paths.last_mut() {
                let should_append = path
                    .last()
                    .is_none_or(|last| (last[0] - point[0]).hypot(last[1] - point[1]) > 0.0025);
                if should_append {
                    path.push(point);
                }
            }
        }
        Phase::Up => {
            if drag.cancelled() {
                let drop_last = s
                    .pdf_tools
                    .signature_raw_paths
                    .last()
                    .is_some_and(|path| path.len() < 2);
                if drop_last {
                    s.pdf_tools.signature_raw_paths.pop();
                }
            } else if let Some(path) = s.pdf_tools.signature_raw_paths.last_mut() {
                let should_append = path
                    .last()
                    .is_none_or(|last| (last[0] - point[0]).hypot(last[1] - point[1]) > 0.001);
                if should_append {
                    path.push(point);
                }
            }
        }
    }
}

fn start_images_load(s: &mut State) {
    let mut paths: Vec<PathBuf> = Vec::new();
    for entry in &s.pdf_tools.images {
        if matches!(entry.state, ImageEntryState::Pending)
            && !paths.iter().any(|path| same_path(path, &entry.path))
        {
            paths.push(entry.path.clone());
        }
    }
    if paths.is_empty() {
        s.pdf_tools.images_loading = false;
        return;
    }
    s.pdf_tools.images_loading = true;
    s.pdf_tools.images_load_results.request(paths, |paths| {
        paths
            .into_iter()
            .map(|path| {
                let result = (|| -> Result<LoadedImageData, String> {
                    let bytes = std::fs::read(&path).map_err(|error| {
                        format!("Could not read {}: {error}", file_name_of(&path))
                    })?;
                    let (display_width, display_height) =
                        image_dimensions(&bytes).map_err(|error| error.to_string())?;
                    let preview = decode_signature_image(&bytes, false, 1200)
                        .map_err(|error| error.to_string())?;
                    Ok(LoadedImageData {
                        bytes: Arc::new(bytes),
                        display_width,
                        display_height,
                        preview_width: preview.width,
                        preview_height: preview.height,
                        rgba: preview.rgba,
                    })
                })();
                (path, result)
            })
            .collect()
    });
}

fn move_image(s: &mut State, index: usize, direction: i32) {
    if s.pdf_tools.running.is_some() {
        return;
    }
    let len = s.pdf_tools.images.len();
    let Some(target) = index
        .checked_add_signed(direction as isize)
        .filter(|t| *t < len)
    else {
        return;
    };
    s.pdf_tools.images.swap(index, target);
    if s.pdf_tools.images_preview_index == index {
        s.pdf_tools.images_preview_index = target;
    } else if s.pdf_tools.images_preview_index == target {
        s.pdf_tools.images_preview_index = index;
    }
    sync_default_output_name(s);
}

fn remove_image(s: &mut State, index: usize) {
    if s.pdf_tools.running.is_some() || index >= s.pdf_tools.images.len() {
        return;
    }
    s.pdf_tools.images.remove(index);
    if s.pdf_tools.images.is_empty() {
        s.pdf_tools.images_preview_index = 0;
    } else if s.pdf_tools.images_preview_index >= s.pdf_tools.images.len() {
        s.pdf_tools.images_preview_index = s.pdf_tools.images.len() - 1;
    } else if s.pdf_tools.images_preview_index > index {
        s.pdf_tools.images_preview_index -= 1;
    }
    sync_default_output_name(s);
}

fn select_image_preview(s: &mut State, index: usize) {
    if index < s.pdf_tools.images.len() {
        s.pdf_tools.images_preview_index = index;
    }
}

fn start_signature_picker(tx: &mut Tx) {
    let options = rune::FileDialogOptions {
        title: tr("Choose signature image").to_owned(),
        ..Default::default()
    }
    .filter("Images", &["png", "jpg", "jpeg", "webp", "gif"]);
    tx.open_files(options, |s: &mut State, result, _| match result {
        Ok(Some(paths)) => {
            if let Some(path) = paths.into_iter().next() {
                choose_signature_image(s, path);
            }
        }
        Ok(None) => {}
        Err(error) => {
            s.pdf_tools.signature_error = Some(format!("Could not open image picker: {error}"));
        }
    });
}

fn request_pdf_source_picker(tx: &mut Tx) {
    let options = rune::FileDialogOptions {
        title: tr("Choose PDF").to_owned(),
        ..Default::default()
    }
    .filter("PDF", &["pdf"]);
    tx.open_files(options, |s: &mut State, result, _| match result {
        Ok(Some(paths)) => {
            if let Some(path) = paths.into_iter().next() {
                let label = source_stem(&path);
                add_source_path(s, path, label, false);
            }
        }
        Ok(None) => {}
        Err(error) => {
            s.status = format!("Could not open PDF picker: {error}");
        }
    });
}

fn request_merge_files_picker(tx: &mut Tx) {
    let options = rune::FileDialogOptions {
        title: tr("Add PDFs to merge").to_owned(),
        ..Default::default()
    }
    .filter("PDF", &["pdf"]);
    tx.open_files(options, |s: &mut State, result, _| match result {
        Ok(Some(paths)) => {
            if paths.is_empty() {
                return;
            }
            for path in paths {
                let label = source_stem(&path);
                add_merge_path(s, path, label, false);
            }
            s.pdf_tools.picker_target = None;
        }
        Ok(None) => {}
        Err(error) => {
            s.status = format!("Could not open PDF picker: {error}");
        }
    });
}

fn request_image_files_picker(tx: &mut Tx) {
    let options = rune::FileDialogOptions {
        title: tr("Add images").to_owned(),
        ..Default::default()
    }
    .filter("Images", &["png", "jpg", "jpeg", "webp", "gif"]);
    tx.open_files(options, |s: &mut State, result, _| match result {
        Ok(Some(paths)) => {
            if paths.is_empty() {
                return;
            }
            let before = s.pdf_tools.images.len();
            for path in paths {
                s.pdf_tools.images.push(ImageEntry {
                    path,
                    state: ImageEntryState::Pending,
                });
            }
            s.pdf_tools.images_preview_index = if before == 0 {
                0
            } else {
                s.pdf_tools.images_preview_index
            };
            sync_default_output_name(s);
            start_images_load(s);
        }
        Ok(None) => {}
        Err(error) => {
            s.status = format!("Could not open image picker: {error}");
        }
    });
}

fn request_output_folder_picker(tx: &mut Tx) {
    let options = rune::FileDialogOptions {
        title: tr("Choose output folder").to_owned(),
        ..Default::default()
    };
    tx.open_folder(options, |s: &mut State, result, _| match result {
        Ok(Some(folder)) => {
            s.pdf_tools.output_dir = Some(folder);
            s.pdf_tools.output_dir_user_set = true;
            s.status = format!(
                "Output folder: {}",
                s.pdf_tools
                    .output_dir
                    .as_ref()
                    .map(|dir| dir.display().to_string())
                    .unwrap_or_default()
            );
        }
        Ok(None) => {}
        Err(error) => {
            s.status = format!("Could not open folder picker: {error}");
        }
    });
}

fn request_input_paths(request: &ExportRequest) -> Vec<PathBuf> {
    match request {
        ExportRequest::Extract { input, .. }
        | ExportRequest::Delete { input, .. }
        | ExportRequest::Reorder { input, .. }
        | ExportRequest::Split { input, .. }
        | ExportRequest::Compress { input, .. }
        | ExportRequest::Watermark { input, .. }
        | ExportRequest::SignatureImage { input, .. }
        | ExportRequest::SignatureInk { input, .. }
        | ExportRequest::Password { input, .. } => vec![input.clone()],
        ExportRequest::Merge { sources, .. } => sources.clone(),
        ExportRequest::Images { .. } => Vec::new(),
    }
}

fn push_warning(list: &mut Vec<String>, message: impl Into<String>) {
    let message = message.into();
    if !list.contains(&message) {
        list.push(message);
    }
}

fn inspect_source_warnings(
    inspection: &DocumentInspection,
    surgery: bool,
    warnings: &mut Vec<String>,
) {
    if !surgery {
        return;
    }
    if inspection.has_forms {
        push_warning(
            warnings,
            tr(
                "Contains form fields. Page edits keep what copied pages show, but fields tied to removed pages may stop working.",
            ),
        );
    }
    if inspection.has_xfa_form {
        push_warning(
            warnings,
            tr("Contains an XFA form. Page edits do not preserve XFA form behaviour."),
        );
    }
    if inspection.has_attachments {
        push_warning(
            warnings,
            tr(
                "Contains embedded attachments. Page edits copy pages only, so attachments stay with the original file.",
            ),
        );
    }
}

fn fingerprint_for(
    s: &PdfToolsState,
    resolved_dir: Option<&Path>,
    source_path: Option<&Path>,
) -> String {
    let mut parts: Vec<String> = Vec::new();
    parts.push(format!("tool={}", s.tool.key()));
    parts.push(format!(
        "dir={}",
        resolved_dir
            .map(|d| d.to_string_lossy().into_owned())
            .unwrap_or_default()
    ));
    parts.push(format!("name={}", s.output_name.text));
    parts.push(format!(
        "src={}",
        source_path
            .map(|p| p.to_string_lossy().into_owned())
            .unwrap_or_default()
    ));
    match s.tool {
        PdfToolKind::Pages => {
            parts.push(format!("action={}", s.pages_action.key()));
            parts.push(format!(
                "selected={:?}",
                s.selected_pages.iter().collect::<Vec<_>>()
            ));
            parts.push(format!("order={:?}", s.reorder));
        }
        PdfToolKind::Split => {
            parts.push(format!(
                "split={}",
                match s.split_choice {
                    SplitChoice::EveryPage => "every",
                    SplitChoice::Ranges => "ranges",
                }
            ));
            parts.push(format!("ranges={}", s.split_ranges.text));
        }
        PdfToolKind::Merge => {
            parts.push(format!("merge={}", merge_signature_key(&s.merge_sources)));
        }
        PdfToolKind::Compress => {
            parts.push(format!("reduce={}", s.compress_reduce_images));
            parts.push(format!("edge={}", s.compress_max_edge));
            parts.push(format!("quality={}", s.compress_jpeg_quality));
        }
        PdfToolKind::Watermark => {
            parts.push(format!("text={}", s.watermark_text.text));
            parts.push(format!("size={}", s.watermark_size_pt.to_bits()));
            parts.push(format!("opacity={}", s.watermark_opacity.to_bits()));
            parts.push(format!("angle={}", s.watermark_angle_deg.to_bits()));
            parts.push(format!(
                "scope={}",
                match s.watermark_scope {
                    WatermarkScope::All => "all",
                    WatermarkScope::Selected => "selected",
                }
            ));
            parts.push(format!(
                "selected={:?}",
                s.selected_pages.iter().collect::<Vec<_>>()
            ));
        }
        PdfToolKind::Signature => {
            parts.push(format!(
                "mode={}",
                match s.signature_mode {
                    SignatureMode::Image => "image",
                    SignatureMode::Draw => "draw",
                }
            ));
            parts.push(format!(
                "image={}",
                s.signature_path
                    .as_ref()
                    .map(|p| p.to_string_lossy().into_owned())
                    .unwrap_or_default()
            ));
            parts.push(format!("white={}", s.signature_remove_white));
            parts.push(format!("anchor={}", anchor_slug(s.signature_anchor)));
            parts.push(format!("width={}", s.signature_width_fraction.to_bits()));
            parts.push(format!(
                "scope={}",
                match s.signature_scope {
                    SignatureScope::All => "all",
                    SignatureScope::Selected => "selected",
                }
            ));
            parts.push(format!("ink={}", s.signature_ink_color.key()));
            parts.push(format!("aspect={}", s.signature_pad_aspect.to_bits()));
            let mut ink_hash: u64 = 1469598103934665603;
            for path in &s.signature_raw_paths {
                for point in path {
                    for value in point {
                        ink_hash ^= value.to_bits() as u64;
                        ink_hash = ink_hash.wrapping_mul(1099511628211);
                    }
                }
                ink_hash ^= 0xff;
                ink_hash = ink_hash.wrapping_mul(1099511628211);
            }
            parts.push(format!(
                "ink_paths={}:{}",
                s.signature_raw_paths.len(),
                ink_hash
            ));
        }
        PdfToolKind::Images => {
            parts.push(format!(
                "images={}",
                s.images
                    .iter()
                    .map(|entry| entry.path.to_string_lossy().into_owned())
                    .collect::<Vec<_>>()
                    .join("\u{1f}")
            ));
            parts.push(format!(
                "fit={}",
                match s.images_fit {
                    ImagePageFit::ImageSize => "size",
                    ImagePageFit::A4 => "a4",
                    ImagePageFit::Letter => "letter",
                }
            ));
            parts.push(format!("dpi={}", s.images_dpi.to_bits()));
            parts.push(format!("margin={}", s.images_margin_pt.to_bits()));
        }
        PdfToolKind::Password => {
            parts.push(format!(
                "encryption={}",
                match s.password_encryption {
                    PdfEncryption::Aes256 => "aes256",
                    PdfEncryption::Aes128 => "aes128",
                }
            ));
        }
    }
    parts.join("|")
}

fn anchor_slug(anchor: StampAnchor) -> &'static str {
    match anchor {
        StampAnchor::TopLeft => "top-left",
        StampAnchor::TopCenter => "top-center",
        StampAnchor::TopRight => "top-right",
        StampAnchor::MiddleLeft => "middle-left",
        StampAnchor::Center => "center",
        StampAnchor::MiddleRight => "middle-right",
        StampAnchor::BottomLeft => "bottom-left",
        StampAnchor::BottomCenter => "bottom-center",
        StampAnchor::BottomRight => "bottom-right",
    }
}

fn build_watermark_spec(s: &PdfToolsState) -> WatermarkSpec {
    WatermarkSpec {
        text: s.watermark_text.text.trim().to_owned(),
        size_pt: s.watermark_size_pt,
        opacity: s.watermark_opacity,
        angle_deg: s.watermark_angle_deg,
        color: [0.35, 0.35, 0.38],
    }
}

fn plan_push_error(list: &mut Vec<String>, message: String) {
    if !list.contains(&message) {
        list.push(message);
    }
}

fn source_for_plan(
    active_source: Option<&ToolSource>,
    pending: &mut bool,
    errors: &mut Vec<String>,
    lines: &mut Vec<(String, String)>,
) -> Option<(ToolSource, DocumentInspection)> {
    match active_source {
        None => {
            plan_push_error(errors, tr("Choose a PDF first.").to_owned());
            None
        }
        Some(source) => {
            if source.loading && source.inspection.is_none() {
                *pending = true;
                lines.push((tr("Source").to_owned(), tr("Reading…").to_owned()));
                None
            } else if let Some(error) = &source.inspection_error {
                plan_push_error(errors, error.clone());
                None
            } else if let Some(inspection) = &source.inspection {
                let file_line = format!(
                    "{} {} · {}",
                    inspection.page_count,
                    if inspection.page_count == 1 {
                        tr("page")
                    } else {
                        tr("pages")
                    },
                    format_file_size(inspection.file_bytes)
                );
                lines.push((tr("Source").to_owned(), file_line));
                if let Some(blocking) = inspection.blocking_error() {
                    plan_push_error(errors, blocking.to_string());
                    None
                } else {
                    Some((source.clone(), inspection.clone()))
                }
            } else {
                *pending = true;
                lines.push((tr("Source").to_owned(), tr("Reading…").to_owned()));
                None
            }
        }
    }
}

fn plan_export(s: &PdfToolsState, with_request: bool) -> ExportPlan {
    let resolved_dir = s.output_dir.clone().or_else(|| default_output_dir(s));
    let active_source = s.active_source();
    let source_path = active_source.map(|source| source.path.clone());
    let mut pending = false;
    let mut errors: Vec<String> = Vec::new();
    let mut warnings: Vec<String> = Vec::new();
    let mut lines: Vec<(String, String)> = Vec::new();
    let mut outputs: Vec<PlannedOutput> = Vec::new();
    let mut export_label = tr("Export copy").to_owned();
    let mut request: Option<ExportRequest> = None;

    let ensure_source = |pending: &mut bool,
                         errors: &mut Vec<String>,
                         lines: &mut Vec<(String, String)>|
     -> Option<(ToolSource, DocumentInspection)> {
        source_for_plan(active_source, pending, errors, lines)
    };

    let output_name_fallback = match s.tool {
        PdfToolKind::Pages => match s.pages_action {
            PagesAction::Extract => "document-extract".to_owned(),
            PagesAction::Delete => "document-removed".to_owned(),
            PagesAction::Reorder => "document-reordered".to_owned(),
        },
        PdfToolKind::Split => "document-split".to_owned(),
        PdfToolKind::Merge => "merged".to_owned(),
        PdfToolKind::Compress => "document-compressed".to_owned(),
        PdfToolKind::Watermark => "document-watermarked".to_owned(),
        PdfToolKind::Signature => "document-signed".to_owned(),
        PdfToolKind::Images => "images".to_owned(),
        PdfToolKind::Password => "document-protected".to_owned(),
    };

    let add_single_output = |dir: Option<&PathBuf>,
                             outputs: &mut Vec<PlannedOutput>,
                             _errors: &mut Vec<String>,
                             fallback: &str|
     -> Option<PathBuf> {
        let dir = dir?;
        let name = sanitize_output_name(&s.output_name.text, fallback);
        let path = dir.join(&name);
        outputs.push(PlannedOutput { path: path.clone() });
        Some(path)
    };

    match s.tool {
        PdfToolKind::Pages => {
            export_label = match s.pages_action {
                PagesAction::Extract => {
                    let count = s.selected_pages.len();
                    if count == 0 {
                        tr("Extract pages").to_owned()
                    } else {
                        format!(
                            "{} {} {}",
                            tr("Extract"),
                            count,
                            if count == 1 { tr("page") } else { tr("pages") }
                        )
                    }
                }
                PagesAction::Delete => {
                    let count = s.selected_pages.len();
                    if count == 0 {
                        tr("Remove pages").to_owned()
                    } else {
                        format!(
                            "{} {} {}",
                            tr("Remove"),
                            count,
                            if count == 1 { tr("page") } else { tr("pages") }
                        )
                    }
                }
                PagesAction::Reorder => tr("Export reordered PDF").to_owned(),
            };
            if let Some((_, inspection)) = ensure_source(&mut pending, &mut errors, &mut lines) {
                let page_count = inspection.page_count;
                if s.pages_action == PagesAction::Reorder {
                    let order: Vec<u32> = s.reorder.clone();
                    let identity: Vec<u32> = (0..page_count).collect();
                    if order.len() != page_count as usize
                        || !order.iter().copied().eq(identity.iter().copied())
                    {
                        if order.len() != page_count as usize {
                            plan_push_error(
                                &mut errors,
                                tr("The page order does not match this document.").to_owned(),
                            );
                        }
                    }
                    if order.len() == page_count as usize
                        && order.iter().copied().eq(identity.iter().copied())
                    {
                        plan_push_error(
                            &mut errors,
                            tr("Move a page up or down to set a new order first.").to_owned(),
                        );
                    }
                    let order_display = if order.len() > 18 {
                        format!(
                            "{}…",
                            order
                                .iter()
                                .take(18)
                                .map(|p| (p + 1).to_string())
                                .collect::<Vec<_>>()
                                .join(" → ")
                        )
                    } else {
                        order
                            .iter()
                            .map(|p| (p + 1).to_string())
                            .collect::<Vec<_>>()
                            .join(" → ")
                    };
                    lines.push((tr("New order").to_owned(), order_display));
                    lines.push((
                        tr("Result").to_owned(),
                        format!("1 PDF · {page_count} pages"),
                    ));
                    if let Some(path) = add_single_output(
                        resolved_dir.as_ref(),
                        &mut outputs,
                        &mut errors,
                        &output_name_fallback,
                    ) {
                        if errors.is_empty()
                            && order.len() == page_count as usize
                            && !order.iter().copied().eq(identity.iter().copied())
                            && with_request
                        {
                            request = Some(ExportRequest::Reorder {
                                input: source_path.clone().unwrap_or_default(),
                                order,
                                output: path,
                            });
                        }
                    }
                } else {
                    let selected: Vec<u32> = s
                        .selected_pages
                        .iter()
                        .copied()
                        .filter(|page| *page < page_count)
                        .collect();
                    match s.pages_action {
                        PagesAction::Extract => {
                            if selected.is_empty() {
                                plan_push_error(
                                    &mut errors,
                                    tr("Select at least one page to extract.").to_owned(),
                                );
                            }
                            if !selected.is_empty() {
                                lines.push((tr("Keep").to_owned(), format_page_list(&selected)));
                                lines.push((
                                    tr("Result").to_owned(),
                                    format!(
                                        "1 PDF · {} {}",
                                        selected.len(),
                                        if selected.len() == 1 { "page" } else { "pages" }
                                    ),
                                ));
                            }
                            inspect_source_warnings(&inspection, true, &mut warnings);
                            if let Some(path) = add_single_output(
                                resolved_dir.as_ref(),
                                &mut outputs,
                                &mut errors,
                                &output_name_fallback,
                            ) {
                                if errors.is_empty() && with_request {
                                    request = Some(ExportRequest::Extract {
                                        input: source_path.clone().unwrap_or_default(),
                                        pages: selected,
                                        output: path,
                                    });
                                }
                            }
                        }
                        PagesAction::Delete => {
                            if selected.is_empty() {
                                plan_push_error(
                                    &mut errors,
                                    tr("Select the pages you want to delete.").to_owned(),
                                );
                            }
                            if selected.len() == page_count as usize {
                                plan_push_error(
                                    &mut errors,
                                    tr("Deleting every page would leave an empty PDF. Keep at least one page.").to_owned(),
                                );
                            }
                            if !selected.is_empty() && selected.len() < page_count as usize {
                                lines.push((tr("Remove").to_owned(), format_page_list(&selected)));
                                lines.push((
                                    tr("Result").to_owned(),
                                    format!(
                                        "1 PDF · {} {}",
                                        page_count as usize - selected.len(),
                                        if page_count as usize - selected.len() == 1 {
                                            "page"
                                        } else {
                                            "pages"
                                        }
                                    ),
                                ));
                            }
                            inspect_source_warnings(&inspection, true, &mut warnings);
                            if let Some(path) = add_single_output(
                                resolved_dir.as_ref(),
                                &mut outputs,
                                &mut errors,
                                &output_name_fallback,
                            ) {
                                if errors.is_empty() && with_request {
                                    request = Some(ExportRequest::Delete {
                                        input: source_path.clone().unwrap_or_default(),
                                        pages: selected,
                                        output: path,
                                    });
                                }
                            }
                        }
                        PagesAction::Reorder => unreachable!(),
                    }
                }
            }
        }
        PdfToolKind::Split => {
            if let Some((_, inspection)) = ensure_source(&mut pending, &mut errors, &mut lines) {
                let page_count = inspection.page_count;
                let base_name = sanitize_output_name(&s.output_name.text, &output_name_fallback);
                let base_stem = base_name
                    .strip_suffix(".pdf")
                    .unwrap_or(&base_name)
                    .to_owned();
                inspect_source_warnings(&inspection, true, &mut warnings);
                let ranges_result: Result<(Vec<PageRange>, SplitMode), String> =
                    match s.split_choice {
                        SplitChoice::EveryPage => {
                            let ranges: Vec<PageRange> = (0..page_count)
                                .map(|page| PageRange {
                                    start: page,
                                    end: page,
                                })
                                .collect();
                            Ok((ranges, SplitMode::EveryPage))
                        }
                        SplitChoice::Ranges => {
                            match parse_page_ranges(&s.split_ranges.text, page_count) {
                                Ok(ranges) => {
                                    let mode = SplitMode::Ranges(ranges.clone());
                                    Ok((ranges, mode))
                                }
                                Err(error) => Err(error.to_string()),
                            }
                        }
                    };
                match ranges_result {
                    Err(error) => {
                        plan_push_error(&mut errors, error);
                    }
                    Ok((ranges, mode)) => {
                        let part_count = ranges.len();
                        match s.split_choice {
                            SplitChoice::EveryPage => {
                                lines.push((tr("Split").to_owned(), tr("Every page").to_owned()));
                            }
                            SplitChoice::Ranges => {
                                let labels: Vec<String> =
                                    ranges.iter().map(|range| range.label()).collect();
                                let ranges_display = if labels.len() > 5 {
                                    format!(
                                        "{}…",
                                        labels
                                            .iter()
                                            .take(5)
                                            .cloned()
                                            .collect::<Vec<_>>()
                                            .join(" · ")
                                    )
                                } else {
                                    labels.join(" · ")
                                };
                                lines.push((tr("Split").to_owned(), ranges_display));
                                let has_overlap = ranges.iter().enumerate().any(|(i, a)| {
                                    ranges
                                        .iter()
                                        .skip(i + 1)
                                        .any(|b| a.start <= b.end && b.start <= a.end)
                                });
                                if has_overlap {
                                    push_warning(
                                        &mut warnings,
                                        tr(
                                            "Some ranges overlap, so those pages appear in more than one output PDF.",
                                        ),
                                    );
                                }
                            }
                        }
                        let output_pages: u32 = ranges
                            .iter()
                            .map(|range| range.end.saturating_sub(range.start) + 1)
                            .sum();
                        lines.push((
                            tr("Result").to_owned(),
                            format!(
                                "{part_count} {} · {output_pages} {}",
                                if part_count == 1 { "PDF" } else { "PDFs" },
                                if output_pages == 1 { "page" } else { "pages" }
                            ),
                        ));
                        export_label = format!(
                            "{} {} {}",
                            tr("Split into"),
                            part_count,
                            if part_count == 1 {
                                tr("PDF")
                            } else {
                                tr("PDFs")
                            }
                        );
                        let mut targets: Vec<SplitTarget> = Vec::new();
                        if let Some(dir) = resolved_dir.as_ref() {
                            for range in &ranges {
                                let part_name = sanitize_output_name(
                                    &format!("{base_stem}-{}.pdf", range.name_suffix()),
                                    "document",
                                );
                                let path = dir.join(&part_name);
                                if targets
                                    .iter()
                                    .any(|existing| same_path(&existing.path, &path))
                                {
                                    plan_push_error(
                                        &mut errors,
                                        tr("Two split ranges would produce the same file name. Make each range distinct.").to_owned(),
                                    );
                                }
                                outputs.push(PlannedOutput { path: path.clone() });
                                targets.push(SplitTarget {
                                    path,
                                    suffix: range.name_suffix(),
                                    label: range.label(),
                                });
                            }
                        }
                        if errors.is_empty() && with_request {
                            request = Some(ExportRequest::Split {
                                input: source_path.clone().unwrap_or_default(),
                                mode,
                                targets,
                            });
                        }
                    }
                }
            }
        }
        PdfToolKind::Merge => {
            let count = s.merge_sources.len();
            export_label = if count < 2 {
                tr("Merge PDFs").to_owned()
            } else {
                format!(
                    "{} {} {}",
                    tr("Merge"),
                    count,
                    if count == 1 { tr("PDF") } else { tr("PDFs") }
                )
            };
            if count < 2 {
                plan_push_error(
                    &mut errors,
                    tr("Add at least two PDFs to merge.").to_owned(),
                );
            }
            let mut total_pages: u32 = 0;
            let mut all_inspected = true;
            let mut merge_warn_forms = false;
            let mut merge_warn_attachments = false;
            let mut merge_warn_xfa = false;
            let mut source_paths: Vec<PathBuf> = Vec::new();
            for source in &s.merge_sources {
                source_paths.push(source.path.clone());
                if source.loading && source.inspection.is_none() {
                    pending = true;
                    all_inspected = false;
                    continue;
                }
                if let Some(error) = &source.inspection_error {
                    plan_push_error(&mut errors, format!("{}: {error}", source.display_title()));
                    all_inspected = false;
                    continue;
                }
                if let Some(inspection) = &source.inspection {
                    if let Some(blocking) = inspection.blocking_error() {
                        plan_push_error(
                            &mut errors,
                            format!("{}: {blocking}", source.display_title()),
                        );
                        all_inspected = false;
                    } else {
                        total_pages += inspection.page_count;
                        merge_warn_forms |= inspection.has_forms;
                        merge_warn_attachments |= inspection.has_attachments;
                        merge_warn_xfa |= inspection.has_xfa_form;
                    }
                } else {
                    pending = true;
                    all_inspected = false;
                }
            }
            lines.push((
                tr("Sources").to_owned(),
                format!("{} {}", count, if count == 1 { "PDF" } else { "PDFs" }),
            ));
            if all_inspected && count > 0 && total_pages > 0 {
                lines.push((
                    tr("Total").to_owned(),
                    format!(
                        "{} {}",
                        total_pages,
                        if total_pages == 1 { "page" } else { "pages" }
                    ),
                ));
            }
            lines.push((tr("Result").to_owned(), "1 PDF".to_owned()));
            if merge_warn_forms || merge_warn_xfa {
                push_warning(
                    &mut warnings,
                    tr(
                        "Merging copies pages only. Form fields and XFA behaviour from additional sources after the first are not carried over.",
                    ),
                );
            }
            if merge_warn_attachments {
                push_warning(
                    &mut warnings,
                    tr(
                        "Merging copies pages only. Attachments and named destinations from additional sources after the first are not carried over.",
                    ),
                );
            }
            if let Some(path) = add_single_output(
                resolved_dir.as_ref(),
                &mut outputs,
                &mut errors,
                &output_name_fallback,
            ) {
                if errors.is_empty() && !pending && with_request {
                    request = Some(ExportRequest::Merge {
                        sources: source_paths,
                        output: path,
                    });
                }
            }
        }
        PdfToolKind::Compress => {
            export_label = tr("Compress copy").to_owned();
            if let Some((_, inspection)) = ensure_source(&mut pending, &mut errors, &mut lines) {
                lines.push((
                    tr("Original").to_owned(),
                    format_file_size(inspection.file_bytes),
                ));
                let mode_line = if s.compress_reduce_images {
                    format!(
                        "{} · max {} px · JPEG {}",
                        tr("Reduce images"),
                        s.compress_max_edge,
                        s.compress_jpeg_quality
                    )
                } else {
                    tr("Lossless structure").to_owned()
                };
                lines.push((tr("Mode").to_owned(), mode_line));
                lines.push((tr("Result").to_owned(), "1 PDF".to_owned()));
                if s.compress_reduce_images {
                    push_warning(
                        &mut warnings,
                        tr(
                            "Image reduction re-encodes images as JPEG and limits their longest edge. This is lossy and can soften fine detail.",
                        ),
                    );
                }
                push_warning(
                    &mut warnings,
                    tr("If the candidate is not smaller than the original, no file is written."),
                );
                if let Some(path) = add_single_output(
                    resolved_dir.as_ref(),
                    &mut outputs,
                    &mut errors,
                    &output_name_fallback,
                ) {
                    if errors.is_empty() && with_request {
                        request = Some(ExportRequest::Compress {
                            input: source_path.clone().unwrap_or_default(),
                            output: path,
                            options: CompressOptions {
                                reduce_images: s.compress_reduce_images,
                                max_image_edge: s.compress_max_edge,
                                jpeg_quality: s.compress_jpeg_quality,
                            },
                        });
                    }
                }
            }
        }
        PdfToolKind::Watermark => {
            export_label = tr("Add watermark").to_owned();
            if let Some((_, inspection)) = ensure_source(&mut pending, &mut errors, &mut lines) {
                let page_count = inspection.page_count;
                let spec = build_watermark_spec(s);
                if let Err(error) = validate_watermark(&spec) {
                    plan_push_error(&mut errors, error.to_string());
                }
                let pages: Vec<u32> = match s.watermark_scope {
                    WatermarkScope::All => (0..page_count).collect(),
                    WatermarkScope::Selected => s
                        .selected_pages
                        .iter()
                        .copied()
                        .filter(|page| *page < page_count)
                        .collect(),
                };
                if s.watermark_scope == WatermarkScope::Selected && pages.is_empty() {
                    plan_push_error(
                        &mut errors,
                        tr("Select at least one page for the watermark.").to_owned(),
                    );
                }
                let mark_text = if spec.text.is_empty() {
                    "—".to_owned()
                } else {
                    format!("“{}”", spec.text)
                };
                lines.push((
                    tr("Mark").to_owned(),
                    format!(
                        "{} · {} pt · {:.0}%",
                        mark_text,
                        spec.size_pt,
                        spec.opacity * 100.0
                    ),
                ));
                let pages_line = match s.watermark_scope {
                    WatermarkScope::All => format!("{} {}", tr("All"), page_count),
                    WatermarkScope::Selected => format_page_list(&pages),
                };
                lines.push((tr("Pages").to_owned(), pages_line));
                lines.push((tr("Result").to_owned(), "1 PDF".to_owned()));
                if let Some(path) = add_single_output(
                    resolved_dir.as_ref(),
                    &mut outputs,
                    &mut errors,
                    &output_name_fallback,
                ) {
                    if errors.is_empty() && with_request {
                        request = Some(ExportRequest::Watermark {
                            input: source_path.clone().unwrap_or_default(),
                            output: path,
                            pages,
                            spec,
                        });
                    }
                }
            }
        }
        PdfToolKind::Signature => {
            export_label = tr("Place signature").to_owned();
            if let Some((_, inspection)) = ensure_source(&mut pending, &mut errors, &mut lines) {
                let page_count = inspection.page_count;
                let pages: Vec<u32> = match s.signature_scope {
                    SignatureScope::All => (0..page_count).collect(),
                    SignatureScope::Selected => s
                        .selected_pages
                        .iter()
                        .copied()
                        .filter(|page| *page < page_count)
                        .collect(),
                };
                if s.signature_scope == SignatureScope::Selected && pages.is_empty() {
                    plan_push_error(
                        &mut errors,
                        tr("Select at least one page for the signature.").to_owned(),
                    );
                }
                let placement = SignaturePlacement {
                    anchor: s.signature_anchor,
                    width_fraction: s.signature_width_fraction,
                };
                lines.push((
                    tr("Mark").to_owned(),
                    match s.signature_mode {
                        SignatureMode::Image => tr("Signature image").to_owned(),
                        SignatureMode::Draw => tr("Drawn signature").to_owned(),
                    },
                ));
                lines.push((
                    tr("Position").to_owned(),
                    format!(
                        "{} · {:.0}% width",
                        s.signature_anchor.label(),
                        s.signature_width_fraction * 100.0
                    ),
                ));
                lines.push((
                    tr("Pages").to_owned(),
                    match s.signature_scope {
                        SignatureScope::All => format!("All {page_count}"),
                        SignatureScope::Selected => format_page_list(&pages),
                    },
                ));
                lines.push((tr("Result").to_owned(), "1 PDF".to_owned()));
                let mut ink_for_request: Option<NormalizedInk> = None;
                match s.signature_mode {
                    SignatureMode::Image => {
                        if s.signature_loading {
                            pending = true;
                        } else if let Some(error) = &s.signature_error {
                            plan_push_error(
                                &mut errors,
                                format!("{} {}", tr("Signature image:"), error),
                            );
                        } else if s.signature_bytes.is_none() {
                            plan_push_error(
                                &mut errors,
                                tr("Choose a signature image (PNG, JPEG, WebP or GIF).").to_owned(),
                            );
                        }
                    }
                    SignatureMode::Draw => {
                        if s.signature_raw_paths.is_empty() {
                            plan_push_error(
                                &mut errors,
                                tr("Draw your signature in the pad before exporting.").to_owned(),
                            );
                        } else {
                            let ink = normalize_ink_strokes(
                                &s.signature_raw_paths,
                                s.signature_pad_aspect,
                            );
                            if ink.paths.is_empty() {
                                plan_push_error(
                                    &mut errors,
                                    tr("The drawn signature is empty. Draw it again.").to_owned(),
                                );
                            } else {
                                ink_for_request = Some(ink);
                            }
                        }
                    }
                }
                if let Some(path) = add_single_output(
                    resolved_dir.as_ref(),
                    &mut outputs,
                    &mut errors,
                    &output_name_fallback,
                ) {
                    if errors.is_empty() && !pending && with_request {
                        request = match s.signature_mode {
                            SignatureMode::Image => s.signature_bytes.clone().map(|bytes| {
                                ExportRequest::SignatureImage {
                                    input: source_path.clone().unwrap_or_default(),
                                    output: path,
                                    pages,
                                    bytes,
                                    remove_white: s.signature_remove_white,
                                    placement,
                                }
                            }),
                            SignatureMode::Draw => {
                                ink_for_request.map(|ink| ExportRequest::SignatureInk {
                                    input: source_path.clone().unwrap_or_default(),
                                    output: path,
                                    pages,
                                    ink,
                                    color: s.signature_ink_color.rgb(),
                                    placement,
                                })
                            }
                        };
                    }
                }
            }
        }
        PdfToolKind::Images => {
            let count = s.images.len();
            export_label = if count == 0 {
                tr("Create PDF").to_owned()
            } else {
                format!(
                    "{} {} {}",
                    tr("Create PDF from"),
                    count,
                    if count == 1 {
                        tr("image")
                    } else {
                        tr("images")
                    }
                )
            };
            if count == 0 {
                plan_push_error(&mut errors, tr("Add at least one image.").to_owned());
            }
            let mut image_bytes: Vec<Arc<Vec<u8>>> = Vec::new();
            let mut any_pending = false;
            let mut image_errors = Vec::new();
            for entry in &s.images {
                match &entry.state {
                    ImageEntryState::Pending => {
                        any_pending = true;
                        pending = true;
                    }
                    ImageEntryState::Failed(error) => {
                        image_errors.push(format!("{}: {error}", entry.label()));
                    }
                    ImageEntryState::Ready { bytes, .. } => {
                        image_bytes.push(Arc::clone(bytes));
                    }
                }
            }
            let image_error_count = image_errors.len();
            for error in image_errors {
                plan_push_error(&mut errors, error);
            }
            if any_pending {
                lines.push((tr("Images").to_owned(), tr("Reading…").to_owned()));
            } else if count > 0 {
                lines.push((
                    tr("Images").to_owned(),
                    format!("{} {}", count, if count == 1 { "image" } else { "images" }),
                ));
                let setup = match s.images_fit {
                    ImagePageFit::ImageSize => {
                        format!("Original size · {:.0} DPI", s.images_dpi)
                    }
                    ImagePageFit::A4 => format!("A4 · {:.0} pt margins", s.images_margin_pt),
                    ImagePageFit::Letter => {
                        format!("Letter · {:.0} pt margins", s.images_margin_pt)
                    }
                };
                lines.push((tr("Pages").to_owned(), setup));
                lines.push((
                    tr("Result").to_owned(),
                    format!(
                        "1 PDF · {} {}",
                        count,
                        if count == 1 { "page" } else { "pages" }
                    ),
                ));
            }
            if count > 0 && !any_pending && image_error_count == 0 {
                push_warning(
                    &mut warnings,
                    tr(
                        "Each image becomes one page. Transparent images keep their transparency; JPEG photos are embedded without re-encoding when no rotation or size cap applies.",
                    ),
                );
            }
            if let Some(path) = add_single_output(
                resolved_dir.as_ref(),
                &mut outputs,
                &mut errors,
                &output_name_fallback,
            ) {
                if errors.is_empty() && !pending && with_request {
                    request = Some(ExportRequest::Images {
                        images: image_bytes,
                        output: path,
                        options: ImageToPdfOptions {
                            fit: s.images_fit,
                            dpi: s.images_dpi,
                            margin_pt: s.images_margin_pt,
                        },
                    });
                }
            }
        }
        PdfToolKind::Password => {
            export_label = tr("Protect copy").to_owned();
            if let Some((_, inspection)) = ensure_source(&mut pending, &mut errors, &mut lines) {
                lines.push((
                    tr("Encryption").to_owned(),
                    match s.password_encryption {
                        PdfEncryption::Aes256 => "AES-256 · PDF 2.0".to_owned(),
                        PdfEncryption::Aes128 => "AES-128 · PDF 1.7".to_owned(),
                    },
                ));
                lines.push((tr("Result").to_owned(), tr("1 encrypted PDF").to_owned()));
                if inspection.has_forms || inspection.has_attachments {
                    push_warning(
                        &mut warnings,
                        tr(
                            "Forms and attachments stay in the protected copy; readers that can open it will be able to use them.",
                        ),
                    );
                }
                let password = s.password.text.as_str();
                if password.is_empty() {
                    plan_push_error(
                        &mut errors,
                        tr("Enter a password to protect the copy.").to_owned(),
                    );
                } else if password.len() > 127 {
                    plan_push_error(
                        &mut errors,
                        tr("The password must be 127 bytes or fewer.").to_owned(),
                    );
                } else if s.password_confirm.text != password {
                    plan_push_error(&mut errors, tr("The passwords do not match.").to_owned());
                }
                if let Some(path) = add_single_output(
                    resolved_dir.as_ref(),
                    &mut outputs,
                    &mut errors,
                    &output_name_fallback,
                ) {
                    if errors.is_empty() && with_request {
                        request = Some(ExportRequest::Password {
                            input: source_path.clone().unwrap_or_default(),
                            output: path,
                            password: password.to_owned(),
                            encryption: s.password_encryption,
                        });
                    }
                }
            }
        }
    }

    match resolved_dir.as_ref() {
        None => {
            if !pending && errors.is_empty() {
                plan_push_error(&mut errors, tr("Choose an output folder.").to_owned());
            }
        }
        Some(dir) => {
            if !dir.is_dir() && !pending {
                plan_push_error(
                    &mut errors,
                    tr("The output folder no longer exists. Choose another folder.").to_owned(),
                );
            }
        }
    }

    let inputs = if with_request {
        request
            .as_ref()
            .map(request_input_paths)
            .unwrap_or_else(|| vec![source_path.clone().unwrap_or_default()])
    } else {
        match s.tool {
            PdfToolKind::Merge => s
                .merge_sources
                .iter()
                .map(|source| source.path.clone())
                .collect(),
            PdfToolKind::Images => s.images.iter().map(|entry| entry.path.clone()).collect(),
            _ => source_path.clone().into_iter().collect(),
        }
    };
    let inputs: Vec<PathBuf> = inputs
        .into_iter()
        .filter(|path| !path.as_os_str().is_empty())
        .collect();
    for output in &outputs {
        if inputs.iter().any(|input| same_path(input, &output.path)) {
            plan_push_error(
                &mut errors,
                tr("Choose another name or folder. PDF Tools never overwrites its input files.")
                    .to_owned(),
            );
            break;
        }
    }

    let destination_preview = match resolved_dir.as_ref() {
        None => tr("Choose an output folder").to_owned(),
        Some(dir) => {
            if s.tool == PdfToolKind::Split && !outputs.is_empty() {
                let first_name = outputs
                    .first()
                    .map(|output| {
                        output
                            .path
                            .file_name()
                            .map(|name| name.to_string_lossy().into_owned())
                            .unwrap_or_default()
                    })
                    .unwrap_or_default();
                format!(
                    "{} {}: {} …",
                    outputs.len(),
                    if outputs.len() == 1 { "file" } else { "files" },
                    dir.join(&first_name).display()
                )
            } else if let Some(first) = outputs.first() {
                first.path.display().to_string()
            } else {
                dir.join(sanitize_output_name(
                    &s.output_name.text,
                    &output_name_fallback,
                ))
                .display()
                .to_string()
            }
        }
    };

    let fingerprint = fingerprint_for(s, resolved_dir.as_deref(), source_path.as_deref());

    ExportPlan {
        pending,
        errors,
        warnings,
        lines,
        export_label,
        outputs,
        destination_preview,
        fingerprint,
        request,
    }
}

struct CommittedOutput {
    target: PathBuf,
    backup: Option<PathBuf>,
}

fn cleanup_staged_files(staged: &[(PathBuf, PathBuf, usize)]) {
    for (temp, _, _) in staged {
        let _ = std::fs::remove_file(temp);
    }
}

fn rollback_committed(committed: &mut Vec<CommittedOutput>) {
    while let Some(record) = committed.pop() {
        let _ = std::fs::remove_file(&record.target);
        if let Some(backup) = &record.backup {
            let _ = std::fs::rename(backup, &record.target);
        }
    }
}

#[cfg(unix)]
fn sync_export_directories(prepared: &[PreparedOutput]) {
    let mut parents: Vec<&Path> = Vec::new();
    for output in prepared {
        let Some(parent) = output.path.parent() else {
            continue;
        };
        if parents.iter().any(|seen| *seen == parent) {
            continue;
        }
        parents.push(parent);
        if let Ok(dir) = std::fs::File::open(parent) {
            let _ = dir.sync_all();
        }
    }
}

fn write_prepared_outputs(
    prepared: Vec<PreparedOutput>,
    inputs: &[PathBuf],
    allow_overwrite: bool,
    cancel: &Cancellation,
) -> Result<Vec<ExportedFile>, PdfToolError> {
    write_prepared_outputs_impl(prepared, inputs, allow_overwrite, cancel, |_| {})
}

fn write_prepared_outputs_impl(
    prepared: Vec<PreparedOutput>,
    inputs: &[PathBuf],
    allow_overwrite: bool,
    cancel: &Cancellation,
    mut after_commit: impl FnMut(usize),
) -> Result<Vec<ExportedFile>, PdfToolError> {
    if cancel.is_cancelled() {
        return Err(PdfToolError::Cancelled);
    }
    for output in &prepared {
        if inputs.iter().any(|input| same_path(input, &output.path)) {
            return Err(PdfToolError::InvalidOption(
                "Choose another name or folder. PDF Tools never overwrites its input files."
                    .to_owned(),
            ));
        }
    }
    let mut seen: Vec<PathBuf> = Vec::new();
    for output in &prepared {
        if seen.iter().any(|path| same_path(path, &output.path)) {
            return Err(PdfToolError::InvalidOption(
                "Two outputs resolve to the same file. Change the output name.".to_owned(),
            ));
        }
        seen.push(output.path.clone());
    }
    if !allow_overwrite {
        for output in &prepared {
            if output.path.exists() {
                return Err(PdfToolError::InvalidOption(format!(
                    "“{}” already exists. Confirm replacing it or choose another name.",
                    file_name_of(&output.path)
                )));
            }
        }
    }
    let nonce = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|duration| duration.as_nanos())
        .unwrap_or(0);
    let mut staged: Vec<(PathBuf, PathBuf, usize)> = Vec::new();
    for (index, output) in prepared.iter().enumerate() {
        if cancel.is_cancelled() {
            cleanup_staged_files(&staged);
            return Err(PdfToolError::Cancelled);
        }
        let Some(parent) = output.path.parent() else {
            cleanup_staged_files(&staged);
            return Err(PdfToolError::Io(
                "The output path has no folder.".to_owned(),
            ));
        };
        if !parent.is_dir() {
            cleanup_staged_files(&staged);
            return Err(PdfToolError::Io(format!(
                "The output folder {} does not exist.",
                parent.display()
            )));
        }
        let file_name = file_name_of(&output.path);
        let mut temp_path = None;
        for attempt in 0..64u32 {
            let candidate = parent.join(format!(
                ".studium-pdf-{}-{nonce}-{index}-{attempt}.tmp",
                std::process::id()
            ));
            match std::fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(&candidate)
            {
                Ok(mut file) => {
                    if let Err(error) = std::io::Write::write_all(&mut file, &output.bytes)
                        .and_then(|_| std::io::Write::flush(&mut file))
                        .and_then(|_| file.sync_all())
                    {
                        let _ = std::fs::remove_file(&candidate);
                        cleanup_staged_files(&staged);
                        return Err(PdfToolError::Io(format!(
                            "Could not write {}: {error}",
                            file_name
                        )));
                    }
                    temp_path = Some(candidate);
                    break;
                }
                Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => continue,
                Err(error) => {
                    cleanup_staged_files(&staged);
                    return Err(PdfToolError::Io(format!(
                        "Could not create a temporary file beside {}: {error}",
                        file_name
                    )));
                }
            }
        }
        let Some(temp) = temp_path else {
            cleanup_staged_files(&staged);
            return Err(PdfToolError::Io(format!(
                "Could not reserve a temporary file for {file_name}."
            )));
        };
        staged.push((temp, output.path.clone(), output.bytes.len()));
    }
    if cancel.is_cancelled() {
        cleanup_staged_files(&staged);
        return Err(PdfToolError::Cancelled);
    }
    for (_temp, target, _) in &staged {
        if inputs.iter().any(|input| same_path(input, target)) {
            cleanup_staged_files(&staged);
            return Err(PdfToolError::InvalidOption(
                "Choose another name or folder. PDF Tools never overwrites its input files."
                    .to_owned(),
            ));
        }
    }
    if !allow_overwrite {
        if let Some((_, existing, _)) = staged.iter().find(|(_, target, _)| target.exists()) {
            let name = file_name_of(existing);
            cleanup_staged_files(&staged);
            return Err(PdfToolError::InvalidOption(format!(
                "“{name}” already exists. Confirm replacing it or choose another name."
            )));
        }
    }
    let mut committed: Vec<CommittedOutput> = Vec::new();
    for (index, (temp, target, _)) in staged.iter().enumerate() {
        if cancel.is_cancelled() {
            rollback_committed(&mut committed);
            cleanup_staged_files(&staged);
            return Err(PdfToolError::Cancelled);
        }
        if target.exists() {
            if !allow_overwrite {
                rollback_committed(&mut committed);
                cleanup_staged_files(&staged);
                return Err(PdfToolError::InvalidOption(format!(
                    "“{}” already exists. Confirm replacing it or choose another name.",
                    file_name_of(target)
                )));
            }
            if target.is_dir() {
                rollback_committed(&mut committed);
                cleanup_staged_files(&staged);
                return Err(PdfToolError::Io(format!(
                    "Could not replace {}: it is a folder.",
                    file_name_of(target)
                )));
            }
            let Some(parent) = target.parent() else {
                rollback_committed(&mut committed);
                cleanup_staged_files(&staged);
                return Err(PdfToolError::Io(
                    "The output path has no folder.".to_owned(),
                ));
            };
            let mut backup_path = None;
            for attempt in 0..64u32 {
                let candidate = parent.join(format!(
                    ".studium-pdf-backup-{}-{nonce}-{index}-{attempt}.tmp",
                    std::process::id()
                ));
                if candidate.exists() {
                    continue;
                }
                match std::fs::rename(target, &candidate) {
                    Ok(()) => {
                        backup_path = Some(candidate);
                        break;
                    }
                    Err(error) => {
                        rollback_committed(&mut committed);
                        cleanup_staged_files(&staged);
                        return Err(PdfToolError::Io(format!(
                            "Could not replace {}: {error}",
                            file_name_of(target)
                        )));
                    }
                }
            }
            let Some(backup) = backup_path else {
                rollback_committed(&mut committed);
                cleanup_staged_files(&staged);
                return Err(PdfToolError::Io(format!(
                    "Could not reserve a backup for {}.",
                    file_name_of(target)
                )));
            };
            if let Err(error) = std::fs::rename(temp, target) {
                let _ = std::fs::rename(&backup, target);
                rollback_committed(&mut committed);
                cleanup_staged_files(&staged);
                return Err(PdfToolError::Io(format!(
                    "Could not save {}: {error}",
                    file_name_of(target)
                )));
            }
            committed.push(CommittedOutput {
                target: target.clone(),
                backup: Some(backup),
            });
        } else if let Err(error) = std::fs::rename(temp, target) {
            rollback_committed(&mut committed);
            cleanup_staged_files(&staged);
            return Err(PdfToolError::Io(format!(
                "Could not save {}: {error}",
                file_name_of(target)
            )));
        } else {
            committed.push(CommittedOutput {
                target: target.clone(),
                backup: None,
            });
        }
        after_commit(index);
    }
    if cancel.is_cancelled() {
        rollback_committed(&mut committed);
        cleanup_staged_files(&staged);
        return Err(PdfToolError::Cancelled);
    }
    for record in &committed {
        if let Some(backup) = &record.backup {
            let _ = std::fs::remove_file(backup);
        }
    }
    #[cfg(unix)]
    sync_export_directories(&prepared);
    Ok(committed
        .into_iter()
        .zip(prepared.iter())
        .map(|(record, output)| ExportedFile {
            path: record.target,
            label: output.label.clone(),
            size_bytes: output.bytes.len() as u64,
        })
        .collect())
}

fn execute_export(
    request: &ExportRequest,
    allow_overwrite: bool,
    cancel: &Cancellation,
) -> Result<ExportSuccess, PdfToolError> {
    if cancel.is_cancelled() {
        return Err(PdfToolError::Cancelled);
    }
    let inputs = request_input_paths(request);
    match request {
        ExportRequest::Extract {
            input,
            pages,
            output,
        } => {
            let bytes = extract_pages(input, pages, cancel)?;
            let files = write_prepared_outputs(
                vec![PreparedOutput {
                    path: output.clone(),
                    label: tr("Extracted pages").to_owned(),
                    bytes,
                }],
                &inputs,
                allow_overwrite,
                cancel,
            )?;
            Ok(ExportSuccess {
                kind: ResultKind::Success,
                headline: format!(
                    "Extracted {} {}",
                    pages.len(),
                    if pages.len() == 1 { "page" } else { "pages" }
                ),
                detail: format!("Kept {}.", format_page_list(pages)),
                outputs: files,
                clear_password: false,
            })
        }
        ExportRequest::Delete {
            input,
            pages,
            output,
        } => {
            let bytes = delete_pages(input, pages, cancel)?;
            let files = write_prepared_outputs(
                vec![PreparedOutput {
                    path: output.clone(),
                    label: tr("Remaining pages").to_owned(),
                    bytes,
                }],
                &inputs,
                allow_overwrite,
                cancel,
            )?;
            Ok(ExportSuccess {
                kind: ResultKind::Success,
                headline: format!(
                    "Removed {} {}",
                    pages.len(),
                    if pages.len() == 1 { "page" } else { "pages" }
                ),
                detail: format!("Removed {}.", format_page_list(pages)),
                outputs: files,
                clear_password: false,
            })
        }
        ExportRequest::Reorder {
            input,
            order,
            output,
        } => {
            let bytes = reorder_pages(input, order, cancel)?;
            let files = write_prepared_outputs(
                vec![PreparedOutput {
                    path: output.clone(),
                    label: tr("Reordered PDF").to_owned(),
                    bytes,
                }],
                &inputs,
                allow_overwrite,
                cancel,
            )?;
            Ok(ExportSuccess {
                kind: ResultKind::Success,
                headline: format!("Reordered {} pages", order.len()),
                detail: tr("Pages were saved in the new order.").to_owned(),
                outputs: files,
                clear_password: false,
            })
        }
        ExportRequest::Split {
            input,
            mode,
            targets,
        } => {
            let parts = split_pdf(input, mode, cancel)?;
            if parts.len() != targets.len() {
                return Err(PdfToolError::InvalidOption(
                    "The split plan changed while preparing the copy. Try again.".to_owned(),
                ));
            }
            let prepared: Vec<PreparedOutput> = parts
                .into_iter()
                .zip(targets.iter())
                .map(|(part, target)| PreparedOutput {
                    path: target.path.clone(),
                    label: format!("{} · {}", target.label, target.suffix),
                    bytes: part.bytes,
                })
                .collect();
            let files = write_prepared_outputs(prepared, &inputs, allow_overwrite, cancel)?;
            let labels: Vec<String> = targets.iter().map(|target| target.label.clone()).collect();
            Ok(ExportSuccess {
                kind: ResultKind::Success,
                headline: format!(
                    "Split into {} {}",
                    targets.len(),
                    if targets.len() == 1 { "PDF" } else { "PDFs" }
                ),
                detail: format!("Saved {}.", labels.join(" · ")),
                outputs: files,
                clear_password: false,
            })
        }
        ExportRequest::Merge { sources, output } => {
            let merge_sources: Vec<MergeSource> = sources
                .iter()
                .map(|path| MergeSource {
                    path: path.clone(),
                    pages: None,
                })
                .collect();
            let bytes = merge_pdfs(&merge_sources, cancel)?;
            let files = write_prepared_outputs(
                vec![PreparedOutput {
                    path: output.clone(),
                    label: tr("Merged PDF").to_owned(),
                    bytes,
                }],
                &inputs,
                allow_overwrite,
                cancel,
            )?;
            Ok(ExportSuccess {
                kind: ResultKind::Success,
                headline: format!("Merged {} PDFs", sources.len()),
                detail: tr("Sources were combined in the listed order.").to_owned(),
                outputs: files,
                clear_password: false,
            })
        }
        ExportRequest::Compress {
            input,
            output,
            options,
        } => {
            let result = compress_pdf(input, options, cancel)?;
            if !result.smaller || result.bytes.len() >= result.original_bytes {
                return Ok(ExportSuccess {
                    kind: ResultKind::Notice,
                    headline: tr("Already compact — nothing written").to_owned(),
                    detail: format!(
                        "The candidate was {} against an original of {}; no smaller copy was produced. The original file was not changed.",
                        format_file_size(result.bytes.len() as u64),
                        format_file_size(result.original_bytes as u64)
                    ),
                    outputs: Vec::new(),
                    clear_password: false,
                });
            }
            let saved_percent = if result.original_bytes > 0 {
                ((1.0 - result.bytes.len() as f64 / result.original_bytes as f64) * 100.0).round()
                    as i64
            } else {
                0
            };
            let mut detail = format!(
                "{} → {} ({}% smaller).",
                format_file_size(result.original_bytes as u64),
                format_file_size(result.bytes.len() as u64),
                saved_percent
            );
            if result.recompressed_images > 0 {
                detail.push_str(&format!(
                    " Re-encoded {} {}.",
                    result.recompressed_images,
                    if result.recompressed_images == 1 {
                        "image"
                    } else {
                        "images"
                    }
                ));
            }
            let files = write_prepared_outputs(
                vec![PreparedOutput {
                    path: output.clone(),
                    label: tr("Compressed PDF").to_owned(),
                    bytes: result.bytes,
                }],
                &inputs,
                allow_overwrite,
                cancel,
            )?;
            Ok(ExportSuccess {
                kind: ResultKind::Success,
                headline: tr("Compressed copy saved").to_owned(),
                detail,
                outputs: files,
                clear_password: false,
            })
        }
        ExportRequest::Watermark {
            input,
            output,
            pages,
            spec,
        } => {
            let bytes = add_watermark(input, pages, spec, cancel)?;
            let files = write_prepared_outputs(
                vec![PreparedOutput {
                    path: output.clone(),
                    label: tr("Watermarked PDF").to_owned(),
                    bytes,
                }],
                &inputs,
                allow_overwrite,
                cancel,
            )?;
            Ok(ExportSuccess {
                kind: ResultKind::Success,
                headline: tr("Watermark added").to_owned(),
                detail: format!(
                    "“{}” placed on {} {}.",
                    spec.text.trim(),
                    pages.len(),
                    if pages.len() == 1 { "page" } else { "pages" }
                ),
                outputs: files,
                clear_password: false,
            })
        }
        ExportRequest::SignatureImage {
            input,
            output,
            pages,
            bytes,
            remove_white,
            placement,
        } => {
            let stamped =
                stamp_signature_image(input, pages, bytes, *remove_white, *placement, cancel)?;
            let files = write_prepared_outputs(
                vec![PreparedOutput {
                    path: output.clone(),
                    label: tr("Signed PDF").to_owned(),
                    bytes: stamped,
                }],
                &inputs,
                allow_overwrite,
                cancel,
            )?;
            Ok(ExportSuccess {
                kind: ResultKind::Success,
                headline: tr("Signature placed").to_owned(),
                detail: format!(
                    "Signature image placed at {} on {} {}.",
                    placement.anchor.label().to_lowercase(),
                    pages.len(),
                    if pages.len() == 1 { "page" } else { "pages" }
                ),
                outputs: files,
                clear_password: false,
            })
        }
        ExportRequest::SignatureInk {
            input,
            output,
            pages,
            ink,
            color,
            placement,
        } => {
            let stamped = stamp_signature_ink(input, pages, ink, *color, *placement, cancel)?;
            let files = write_prepared_outputs(
                vec![PreparedOutput {
                    path: output.clone(),
                    label: tr("Signed PDF").to_owned(),
                    bytes: stamped,
                }],
                &inputs,
                allow_overwrite,
                cancel,
            )?;
            Ok(ExportSuccess {
                kind: ResultKind::Success,
                headline: tr("Signature placed").to_owned(),
                detail: format!(
                    "Drawn signature placed at {} on {} {}.",
                    placement.anchor.label().to_lowercase(),
                    pages.len(),
                    if pages.len() == 1 { "page" } else { "pages" }
                ),
                outputs: files,
                clear_password: false,
            })
        }
        ExportRequest::Images {
            images,
            output,
            options,
        } => {
            let raw: Vec<Vec<u8>> = images.iter().map(|bytes| bytes.as_ref().clone()).collect();
            let bytes = images_to_pdf(&raw, options, cancel)?;
            let files = write_prepared_outputs(
                vec![PreparedOutput {
                    path: output.clone(),
                    label: tr("Images PDF").to_owned(),
                    bytes,
                }],
                &inputs,
                allow_overwrite,
                cancel,
            )?;
            Ok(ExportSuccess {
                kind: ResultKind::Success,
                headline: format!(
                    "Created PDF from {} {}",
                    images.len(),
                    if images.len() == 1 { "image" } else { "images" }
                ),
                detail: format!(
                    "{} {} saved with {} pages.",
                    images.len(),
                    if images.len() == 1 { "image" } else { "images" },
                    images.len()
                ),
                outputs: files,
                clear_password: false,
            })
        }
        ExportRequest::Password {
            input,
            output,
            password,
            encryption,
        } => {
            let bytes = protect_pdf(input, password, *encryption, cancel)?;
            let files = write_prepared_outputs(
                vec![PreparedOutput {
                    path: output.clone(),
                    label: tr("Protected PDF").to_owned(),
                    bytes,
                }],
                &inputs,
                allow_overwrite,
                cancel,
            )?;
            let label = match encryption {
                PdfEncryption::Aes256 => "AES-256 (PDF 2.0)",
                PdfEncryption::Aes128 => "AES-128 (PDF 1.7)",
            };
            Ok(ExportSuccess {
                kind: ResultKind::Success,
                headline: tr("Password-protected copy saved").to_owned(),
                detail: format!(
                    "Encrypted with {label}. Keep the password safe; PDF Tools does not store it and cannot recover it."
                ),
                outputs: files,
                clear_password: true,
            })
        }
    }
}

fn begin_export(
    s: &mut State,
    request: ExportRequest,
    fingerprint: String,
    label: String,
    allow_overwrite: bool,
) {
    s.pdf_tools.job_counter += 1;
    let id = s.pdf_tools.job_counter;
    let cancellation = Cancellation::new();
    let worker_cancel = cancellation.clone();
    s.pdf_tools.export_results.request(
        (id, request, allow_overwrite, worker_cancel.clone()),
        move |(id, request, allow_overwrite, worker_cancel)| {
            let result = execute_export(&request, allow_overwrite, &worker_cancel);
            (id, result)
        },
    );
    s.pdf_tools.running = Some(RunningExport {
        id,
        label: label.clone(),
        fingerprint,
        cancellation,
    });
    s.pdf_tools.result = None;
    s.pdf_tools.notice = None;
    s.status = format!("Exporting: {label}");
}

fn export_clicked(s: &mut State) {
    if s.pdf_tools.running.is_some() || s.pdf_tools.overwrite_pending.is_some() {
        return;
    }
    let plan = plan_export(&s.pdf_tools, true);
    if plan.pending || !plan.errors.is_empty() {
        return;
    }
    let Some(request) = plan.request else {
        return;
    };
    let existing: Vec<PathBuf> = plan
        .outputs
        .iter()
        .filter(|output| output.path.exists())
        .map(|output| output.path.clone())
        .collect();
    if !existing.is_empty() {
        s.pdf_tools.overwrite_pending = Some(PendingOverwrite {
            request,
            fingerprint: plan.fingerprint,
            label: plan.export_label,
            existing,
        });
        return;
    }
    begin_export(s, request, plan.fingerprint, plan.export_label, false);
}

fn confirm_overwrite(s: &mut State) {
    let Some(pending) = s.pdf_tools.overwrite_pending.take() else {
        return;
    };
    begin_export(s, pending.request, pending.fingerprint, pending.label, true);
}

pub(crate) fn cancel_overwrite(s: &mut State) {
    if let Some(pending) = s.pdf_tools.overwrite_pending.take() {
        s.pdf_tools.notice = Some((
            pending.fingerprint,
            tr("Existing files were kept. Change the name or folder to export without replacing them.").to_owned(),
        ));
    }
}

fn cancel_running_export(s: &mut State) {
    if let Some(running) = s.pdf_tools.running.as_ref() {
        running.cancellation.cancel();
        s.status = tr("Cancelling export").to_owned();
    }
}

fn dismiss_result(s: &mut State) {
    s.pdf_tools.result = None;
}

fn reveal_result_file(s: &mut State, tx: &mut Tx, index: usize) {
    let Some(result) = s.pdf_tools.result.as_ref() else {
        return;
    };
    let Some(file) = result.outputs.get(index) else {
        return;
    };
    let path = file.path.clone();
    let label = file_name_of(&path);
    match tx.reveal_path(&path) {
        Ok(()) => s.status = format!("Revealing {label}"),
        Err(error) => s.status = format!("Could not reveal {label}: {error}"),
    }
}

fn desired_pdf_preview(s: &PdfToolsState) -> Option<(PathBuf, u32)> {
    match s.tool {
        PdfToolKind::Images => None,
        PdfToolKind::Merge => {
            let mut found = None;
            for source in &s.merge_sources {
                if let Some(inspection) = s.usable_inspection(source) {
                    if inspection.page_count > 0 {
                        found = Some((source.path.clone(), 0));
                        break;
                    }
                }
            }
            found
        }
        _ => {
            let (source, inspection) = s.source_ready()?;
            if inspection.page_count == 0 {
                return None;
            }
            let page = s.preview_page.min(inspection.page_count - 1);
            Some((source.path.clone(), page))
        }
    }
}

fn ensure_pdf_preview_requested(s: &mut PdfToolsState) -> bool {
    let desired = desired_pdf_preview(s);
    if s.preview_key_requested == desired {
        return false;
    }
    s.preview_key_requested = desired.clone();
    s.preview_error = None;
    s.preview_bitmap = None;
    match desired {
        Some((path, page)) => {
            s.preview_loading = true;
            s.preview_results
                .request((path.clone(), page), |(path, page)| {
                    let mut engine = PdfiumEngine;
                    let result = render_page_cached(&mut engine, &path, page, 860)
                        .map_err(|error| error.to_string());
                    (path, page, result)
                });
        }
        None => {
            s.preview_loading = false;
        }
    }
    true
}

pub(crate) fn poll_pdf_tools(s: &mut State, tx: &mut Tx) -> bool {
    let (changed, scroll) = poll_pdf_tools_core(s);
    if let Some(key) = scroll {
        tx.scroll_into_view(key);
    }
    changed
}

pub(crate) fn poll_pdf_tools_core(s: &mut State) -> (bool, Option<&'static str>) {
    let mut changed = false;
    let mut scroll: Option<&'static str> = None;

    if let Some((path, result)) = s.pdf_tools.inspect_results.take() {
        let active_index = s.pdf_tools.active_source;
        if let Some(index) = active_index {
            if let Some(source) = s.pdf_tools.sources.get_mut(index) {
                if same_path(&source.path, &path) {
                    source.loading = false;
                    match result {
                        Ok(inspection) => {
                            let page_count = inspection.page_count;
                            source.inspection = Some(inspection);
                            source.inspection_error = None;
                            if s.pdf_tools.tool == PdfToolKind::Pages
                                && s.pdf_tools.reorder.len() != page_count as usize
                            {
                                s.pdf_tools.reorder = (0..page_count).collect();
                            }
                            s.pdf_tools.selected_pages.retain(|page| *page < page_count);
                            if s.pdf_tools.preview_page >= page_count {
                                s.pdf_tools.preview_page = 0;
                            }
                        }
                        Err(error) => {
                            source.inspection = None;
                            source.inspection_error = Some(error);
                        }
                    }
                    changed = true;
                }
            }
        }
    }

    if let Some(results) = s.pdf_tools.merge_inspect_results.take() {
        s.pdf_tools.merge_inspections_pending = false;
        for (path, result) in results {
            let mut matched = false;
            for source in &mut s.pdf_tools.merge_sources {
                if same_path(&source.path, &path) {
                    source.loading = false;
                    match &result {
                        Ok(inspection) => {
                            source.inspection = Some(inspection.clone());
                            source.inspection_error = None;
                        }
                        Err(error) => {
                            source.inspection = None;
                            source.inspection_error = Some(error.clone());
                        }
                    }
                    matched = true;
                }
            }
            if matched {
                changed = true;
            }
        }
        if s.pdf_tools
            .merge_sources
            .iter()
            .any(|source| source.loading && source.inspection.is_none())
        {
            request_merge_inspections(s);
        }
    }

    if let Some((path, page, result)) = s.pdf_tools.preview_results.take() {
        if s.pdf_tools.preview_key_requested.as_ref() == Some(&(path.clone(), page)) {
            s.pdf_tools.preview_loading = false;
            match result {
                Ok(image) => {
                    let pixels = Pixels::new();
                    pixels.set(image.width, image.height, image.rgba);
                    s.pdf_tools.preview_bitmap = Some(PreviewBitmap { path, page, pixels });
                    s.pdf_tools.preview_error = None;
                }
                Err(error) => {
                    s.pdf_tools.preview_bitmap = None;
                    s.pdf_tools.preview_error = Some(error);
                }
            }
            changed = true;
        }
    }

    if let Some((path, remove_white, result)) = s.pdf_tools.signature_preview_results.take() {
        if s.pdf_tools.signature_key_requested.as_ref() == Some(&(path.clone(), remove_white)) {
            s.pdf_tools.signature_loading = false;
            match result {
                Ok(data) => {
                    let pixels = Pixels::new();
                    pixels.set(data.width, data.height, data.rgba);
                    s.pdf_tools.signature_bytes = Some(data.bytes);
                    s.pdf_tools.signature_preview = Some(SignatureImagePreview {
                        width: data.width,
                        height: data.height,
                        pixels,
                    });
                    s.pdf_tools.signature_error = None;
                }
                Err(error) => {
                    s.pdf_tools.signature_bytes = None;
                    s.pdf_tools.signature_preview = None;
                    s.pdf_tools.signature_error = Some(error);
                }
            }
            changed = true;
        }
    }

    if let Some(results) = s.pdf_tools.images_load_results.take() {
        s.pdf_tools.images_loading = false;
        for (path, result) in results {
            let pending: Vec<usize> = s
                .pdf_tools
                .images
                .iter()
                .enumerate()
                .filter(|(_, entry)| {
                    matches!(entry.state, ImageEntryState::Pending) && same_path(&entry.path, &path)
                })
                .map(|(index, _)| index)
                .collect();
            if pending.is_empty() {
                continue;
            }
            match result {
                Ok(data) => {
                    let pixels = Pixels::new();
                    pixels.set(data.preview_width, data.preview_height, data.rgba);
                    for index in pending {
                        if let Some(entry) = s.pdf_tools.images.get_mut(index) {
                            entry.state = ImageEntryState::Ready {
                                bytes: Arc::clone(&data.bytes),
                                display_width: data.display_width,
                                display_height: data.display_height,
                                preview: SignatureImagePreview {
                                    width: data.preview_width,
                                    height: data.preview_height,
                                    pixels: pixels.clone(),
                                },
                            };
                        }
                    }
                }
                Err(error) => {
                    for index in pending {
                        if let Some(entry) = s.pdf_tools.images.get_mut(index) {
                            entry.state = ImageEntryState::Failed(error.clone());
                        }
                    }
                }
            }
            changed = true;
        }
        if s.pdf_tools
            .images
            .iter()
            .any(|entry| matches!(entry.state, ImageEntryState::Pending))
        {
            start_images_load(s);
        }
    }

    if let Some((id, result)) = s.pdf_tools.export_results.take() {
        if let Some(running) = s.pdf_tools.running.as_ref() {
            if running.id == id {
                let running = s.pdf_tools.running.take().expect("checked above");
                match result {
                    Ok(success) => {
                        if success.clear_password {
                            s.pdf_tools.password = TextEdit::default();
                            s.pdf_tools.password_confirm = TextEdit::default();
                        }
                        let folder = success
                            .outputs
                            .first()
                            .and_then(|file| file.path.parent().map(Path::to_path_buf));
                        let outputs: Vec<ExportedFileView> = success
                            .outputs
                            .iter()
                            .map(|file| ExportedFileView {
                                path: file.path.clone(),
                                label: file.label.clone(),
                                size_bytes: file.size_bytes,
                            })
                            .collect();
                        s.pdf_tools.result = Some(ExportResultView {
                            tool: s.pdf_tools.tool,
                            fingerprint: running.fingerprint.clone(),
                            kind: success.kind,
                            headline: success.headline.clone(),
                            detail: success.detail,
                            outputs,
                        });
                        s.pdf_tools.notice = None;
                        s.status = match folder {
                            Some(folder) if !success.outputs.is_empty() => {
                                format!("{} · saved to {}", success.headline, folder.display())
                            }
                            _ => success.headline,
                        };
                        s.pdf_tools.overwrite_pending = None;
                        scroll = Some("pdf-result");
                    }
                    Err(PdfToolError::Cancelled) => {
                        s.pdf_tools.notice = Some((
                            running.fingerprint.clone(),
                            tr("Export cancelled. Nothing was written.").to_owned(),
                        ));
                        s.status = tr("Export cancelled").to_owned();
                    }
                    Err(error) => {
                        let detail = error.to_string();
                        s.pdf_tools.result = Some(ExportResultView {
                            tool: s.pdf_tools.tool,
                            fingerprint: running.fingerprint.clone(),
                            kind: ResultKind::Error,
                            headline: tr("Export failed").to_owned(),
                            detail,
                            outputs: Vec::new(),
                        });
                        s.status = tr("Export failed").to_owned();
                        scroll = Some("pdf-result");
                    }
                }
                changed = true;
            }
        }
    }

    if s.pdf_tools.open {
        if s.pdf_tools.running.is_some() {
            // Coalesce wakeups while the worker runs; its result fires poll again.
        }
        if ensure_pdf_preview_requested(&mut s.pdf_tools) {
            changed = true;
        }
    }

    (changed, scroll)
}

fn visible_result<'a>(s: &'a PdfToolsState, fingerprint: &str) -> Option<&'a ExportResultView> {
    s.result
        .as_ref()
        .filter(|result| result.tool == s.tool && result.fingerprint == fingerprint)
}

fn visible_notice<'a>(s: &'a PdfToolsState, fingerprint: &str) -> Option<&'a str> {
    s.notice
        .as_ref()
        .filter(|(notice_fingerprint, _)| notice_fingerprint == fingerprint)
        .map(|(_, text)| text.as_str())
}

fn choice_chip(
    design: &Design,
    key: impl Into<String>,
    label: impl Into<String>,
    selected: bool,
    disabled: bool,
) -> El {
    let p = design.palette;
    let key: String = key.into();
    let label = label.into();
    row()
        .key(key)
        .role("radio")
        .label(label.clone())
        .checked(selected)
        .disabled(disabled)
        .focusable(!disabled)
        .focus_selected(selected && !disabled)
        .press_on_return()
        .focus_ring(2.0, 2.0, p.focus)
        .h(design.control_height().max(28.0))
        .px(10.0)
        .center()
        .gap(5.0)
        .radius(3.0)
        .fill(if selected { p.selected } else { p.quiet })
        .border(1.0, if selected { p.lead } else { p.rule })
        .hover(if disabled {
            Color::TRANSPARENT
        } else {
            p.inset
        })
        .child(
            text(label)
                .font(if selected {
                    design.label()
                } else {
                    design.body()
                })
                .color(if disabled {
                    p.muted
                } else if selected {
                    p.ink
                } else {
                    p.supporting
                }),
        )
}

fn radio_group(_design: &Design, key: &str, label: &str) -> El {
    row()
        .key(key)
        .role("radiogroup")
        .label(label)
        .focus_group()
        .focus_follows()
        .w_full()
        .gap(6.0)
        .flex_wrap()
        .items_center()
}

fn radio_card(
    design: &Design,
    key: impl Into<String>,
    title: &str,
    caption: &str,
    selected: bool,
    disabled: bool,
) -> El {
    let p = design.palette;
    let key: String = key.into();
    let mark = el()
        .w(15.0)
        .h(15.0)
        .radius(8.0)
        .border(1.5, if selected { p.lead } else { p.strong_rule })
        .center()
        .child(if selected {
            el().w(7.0).h(7.0).radius(4.0).fill(p.lead)
        } else {
            el()
        });
    row()
        .key(key)
        .role("radio")
        .label(title.to_owned())
        .description(caption.to_owned())
        .checked(selected)
        .disabled(disabled)
        .focusable(!disabled)
        .focus_selected(selected && !disabled)
        .press_on_return()
        .focus_ring(2.0, 2.0, p.focus)
        .w_full()
        .gap(9.0)
        .padding(10.0)
        .items_start()
        .radius(3.0)
        .fill(if selected { p.selected } else { p.quiet })
        .border(1.0, if selected { p.lead } else { p.rule })
        .hover(if disabled {
            Color::TRANSPARENT
        } else {
            p.inset
        })
        .child(el().pt(2.0).child(mark))
        .child(
            col()
                .grow(1.0)
                .min_w(0.0)
                .gap(2.0)
                .child(
                    text(title)
                        .font(if selected {
                            design.label()
                        } else {
                            design.body()
                        })
                        .color(if disabled { p.muted } else { p.ink }),
                )
                .child(
                    text(caption)
                        .font(design.caption())
                        .color(if disabled { p.muted } else { p.supporting })
                        .wrap(),
                ),
        )
}

fn checkbox_control(design: &Design, key: &str, label: &str, checked: bool, disabled: bool) -> El {
    let p = design.palette;
    let mark = el()
        .w(16.0)
        .h(16.0)
        .radius(3.0)
        .border(1.0, if checked { p.action } else { p.strong_rule })
        .fill(if checked {
            p.action
        } else {
            Color::TRANSPARENT
        })
        .center()
        .child(if checked {
            icon("check", p.on_action, 11.0)
        } else {
            el()
        });
    row()
        .key(key)
        .role("checkbox")
        .label(label.to_owned())
        .checked(checked)
        .disabled(disabled)
        .focusable(!disabled)
        .press_on_return()
        .focus_ring(2.0, 2.0, p.focus)
        .w_full()
        .gap(8.0)
        .center_y()
        .padding(4.0)
        .radius(3.0)
        .hover(if disabled {
            Color::TRANSPARENT
        } else {
            p.inset
        })
        .child(mark)
        .child(
            text(label.to_owned())
                .font(design.body())
                .color(if disabled { p.muted } else { p.ink }),
        )
}

fn mini_icon_button(
    design: &Design,
    key: impl Into<String>,
    label: impl Into<String>,
    icon_name: &str,
    disabled: bool,
) -> El {
    let p = design.palette;
    let key: String = key.into();
    let label = label.into();
    row()
        .key(key)
        .role("button")
        .label(label)
        .disabled(disabled)
        .focusable(!disabled)
        .press_on_return()
        .focus_ring(2.0, 1.5, p.focus)
        .w(28.0)
        .h(28.0)
        .center()
        .radius(3.0)
        .fill(Color::TRANSPARENT)
        .hover(if disabled {
            Color::TRANSPARENT
        } else {
            p.inset
        })
        .child(icon(
            icon_name,
            if disabled { p.rule } else { p.supporting },
            14.0,
        ))
}

fn text_field_el(
    design: &Design,
    edit: &TextEdit,
    key: &str,
    label: &str,
    placeholder: &str,
    locked: bool,
) -> El {
    let p = design.palette;
    text_input(edit, design.body())
        .key(key)
        .label(label.to_owned())
        .placeholder(placeholder.to_owned(), p.muted)
        .single_line()
        .color(p.ink)
        .w_full()
        .min_w(0.0)
        .h(design.control_height().max(28.0))
        .px(8.0)
        .radius(3.0)
        .fill(p.ground)
        .border(1.0, p.rule)
        .disabled(locked)
}

fn options_section(design: &Design, title: &str, content: El) -> El {
    let mut hash: u64 = 1469598103934665603;
    for byte in title.bytes() {
        hash ^= byte as u64;
        hash = hash.wrapping_mul(1099511628211);
    }
    col()
        .key(format!("pdf-option-section-{hash:016x}"))
        .w_full()
        .gap(8.0)
        .child(section_heading(design, title.to_owned()))
        .child(content)
}

fn caption_text(design: &Design, message: impl Into<String>) -> El {
    text(message.into())
        .font(design.caption())
        .color(design.palette.supporting)
        .wrap()
}

fn note_block(design: &Design, key: &str, icon_name: &str, message: &str) -> El {
    let p = design.palette;
    row()
        .key(key)
        .w_full()
        .gap(8.0)
        .padding(10.0)
        .radius(3.0)
        .fill(p.inset)
        .items_start()
        .child(el().pt(1.0).child(icon(icon_name, p.muted, 14.0)))
        .child(
            text(message.to_owned())
                .font(design.caption())
                .color(p.supporting)
                .wrap()
                .grow(1.0),
        )
}

fn tool_banner(s: &PdfToolsState, design: &Design) -> El {
    let p = design.palette;
    let tool = s.tool;
    col()
        .key("pdf-tool-banner")
        .w_full()
        .gap(2.0)
        .child(
            text(tool.label())
                .key("pdf-tool-heading")
                .role("heading")
                .level(2)
                .font(design.heading())
                .color(p.ink),
        )
        .child(
            text(tool.hint())
                .key("pdf-tool-hint")
                .font(design.caption())
                .color(p.supporting)
                .wrap(),
        )
}

fn vertical_tool_index(s: &PdfToolsState, design: &Design, width: f32) -> El {
    let p = design.palette;
    let locked = s.running.is_some();
    let compact = design.preset == LayoutPreset::Register;
    let mut list = col().key("pdf-tool-list").w_full().gap(2.0);
    for tool in PdfToolKind::ALL {
        let active = s.tool == tool;
        let mut button = row()
            .key(format!("pdf-tool-{}", tool.key()))
            .role("tab")
            .label(tool.label())
            .description(tool.hint())
            .checked(active)
            .disabled(locked)
            .focusable(!locked)
            .focus_selected(active && !locked)
            .press_on_return()
            .focus_ring(2.0, 2.0, p.focus)
            .w_full()
            .h(if compact {
                design.row_height().max(32.0)
            } else {
                design.row_height().max(34.0)
            })
            .px(10.0)
            .gap(8.0)
            .center_y()
            .radius(3.0)
            .fill(if active {
                p.selected
            } else {
                Color::TRANSPARENT
            })
            .hover(if locked { Color::TRANSPARENT } else { p.inset })
            .border_sides([if active { 2.0 } else { 0.0 }, 0.0, 0.0, 0.0], p.lead)
            .on_press(move |s: &mut State| select_tool(s, tool));
        button = button
            .child(icon(
                tool.icon(),
                if active { p.lead } else { p.supporting },
                16.0,
            ))
            .child(
                text(tool.label())
                    .font(if active {
                        design.label()
                    } else {
                        design.body()
                    })
                    .color(if locked {
                        p.muted
                    } else if active {
                        p.ink
                    } else {
                        p.supporting
                    })
                    .grow(1.0)
                    .truncate(),
            );
        list = list.child(button);
    }
    col()
        .key("pdf-tools-index")
        .w(width)
        .h_full()
        .min_h(0.0)
        .fill(p.quiet)
        .border_sides([0.0, 0.0, 1.0, 0.0], p.rule)
        .padding(12.0)
        .gap(10.0)
        .child(
            col()
                .w_full()
                .gap(2.0)
                .child(
                    text(tr("PDF Tools"))
                        .key("pdf-tools-title")
                        .role("heading")
                        .level(1)
                        .font(if compact {
                            design.heading()
                        } else {
                            design.selected_title()
                        })
                        .color(p.ink),
                )
                .child(
                    text(tr("New copies only"))
                        .font(design.caption())
                        .color(p.muted),
                ),
        )
        .child(el().w_full().h(1.0).fill(p.rule))
        .child(
            col()
                .w_full()
                .grow(1.0)
                .min_h(0.0)
                .scroll(ScrollSpec {
                    stick_bottom: false,
                })
                .child(list),
        )
}

fn horizontal_tool_strip(s: &PdfToolsState, design: &Design) -> El {
    let p = design.palette;
    let locked = s.running.is_some();
    let mut strip = row()
        .key("pdf-tools-index")
        .w_full()
        .h(44.0)
        .px(12.0)
        .gap(4.0)
        .center_y()
        .fill(p.quiet)
        .border_sides([0.0, 0.0, 0.0, 1.0], p.rule)
        .scroll_x();
    for tool in PdfToolKind::ALL {
        let active = s.tool == tool;
        strip = strip.child(
            row()
                .key(format!("pdf-tool-{}", tool.key()))
                .role("tab")
                .label(tool.label())
                .description(tool.hint())
                .checked(active)
                .disabled(locked)
                .focusable(!locked)
                .focus_selected(active && !locked)
                .press_on_return()
                .focus_ring(2.0, 2.0, p.focus)
                .h(32.0)
                .px(10.0)
                .center()
                .gap(6.0)
                .radius(3.0)
                .fill(if active {
                    p.selected
                } else {
                    Color::TRANSPARENT
                })
                .hover(if locked { Color::TRANSPARENT } else { p.inset })
                .border_sides([0.0, 0.0, 0.0, if active { 2.0 } else { 0.0 }], p.lead)
                .on_press(move |s: &mut State| select_tool(s, tool))
                .child(icon(
                    tool.icon(),
                    if active { p.lead } else { p.supporting },
                    15.0,
                ))
                .child(
                    text(tool.label())
                        .font(if active {
                            design.label()
                        } else {
                            design.body()
                        })
                        .color(if locked {
                            p.muted
                        } else if active {
                            p.ink
                        } else {
                            p.supporting
                        }),
                ),
        );
    }
    strip
}

fn fieldwork_band(_s: &PdfToolsState, design: &Design) -> El {
    let p = design.palette;
    col()
        .key("pdf-tools-band")
        .w_full()
        .gap(2.0)
        .px(20.0)
        .py(12.0)
        .fill(p.quiet)
        .child(
            row()
                .w_full()
                .gap(12.0)
                .center_y()
                .child(
                    text(tr("PDF Tools"))
                        .key("pdf-tools-title")
                        .role("heading")
                        .level(1)
                        .font(design.selected_title())
                        .color(p.ink)
                        .grow(1.0),
                )
                .child(
                    row()
                        .gap(6.0)
                        .center_y()
                        .child(icon("lock", p.muted, 13.0))
                        .child(
                            text(tr("Local copies · originals untouched"))
                                .font(design.caption())
                                .color(p.muted),
                        ),
                ),
        )
        .child(
            text(tr("Split, merge, compress, sign, watermark and protect a new copy without touching the original or its library record."))
                .font(design.caption())
                .color(p.supporting)
                .wrap(),
        )
}

fn narrow_header(design: &Design) -> El {
    let p = design.palette;
    col()
        .key("pdf-tools-band")
        .w_full()
        .gap(2.0)
        .px(16.0)
        .py(12.0)
        .fill(p.quiet)
        .border_sides([0.0, 0.0, 0.0, 1.0], p.rule)
        .child(
            text(tr("PDF Tools"))
                .key("pdf-tools-title")
                .role("heading")
                .level(1)
                .font(design.selected_title())
                .color(p.ink),
        )
        .child(
            text(tr(
                "New copies only. Originals, attachments and annotations stay untouched.",
            ))
            .font(design.caption())
            .color(p.supporting)
            .wrap(),
        )
}

fn source_badges(s: &PdfToolsState, design: &Design) -> Option<El> {
    let source = s.active_source()?;
    let inspection = source.inspection.as_ref()?;
    let p = design.palette;
    let mut badges: Vec<(String, Color)> = Vec::new();
    if inspection.encrypted {
        badges.push((tr("Password-protected").to_owned(), p.error));
    }
    if inspection.signed {
        badges.push((tr("Signed").to_owned(), p.error));
    }
    if inspection.has_xfa_form {
        badges.push((tr("XFA form").to_owned(), p.supporting));
    } else if inspection.has_forms {
        badges.push((tr("Forms").to_owned(), p.supporting));
    }
    if inspection.has_attachments {
        badges.push((tr("Attachments").to_owned(), p.supporting));
    }
    if badges.is_empty() {
        return None;
    }
    let mut row_el = row().gap(4.0).flex_wrap();
    for (label, color) in badges {
        row_el = row_el.child(
            row()
                .h(20.0)
                .px(6.0)
                .center()
                .radius(3.0)
                .fill(p.inset)
                .child(text(label).font(design.caption()).color(color)),
        );
    }
    Some(row_el)
}

fn source_bar(s: &PdfToolsState, design: &Design) -> El {
    let p = design.palette;
    let locked = s.running.is_some();
    let mut bar = row()
        .key("pdf-source-bar")
        .w_full()
        .px(16.0)
        .py(10.0)
        .gap(12.0)
        .center_y()
        .fill(p.quiet)
        .border_sides([0.0, 0.0, 0.0, 1.0], p.rule);
    match s.tool {
        PdfToolKind::Merge => {
            let count = s.merge_sources.len();
            bar = bar
                .child(icon("merge", p.supporting, 18.0))
                .child(
                    col()
                        .grow(1.0)
                        .min_w(0.0)
                        .gap(1.0)
                        .child(
                            text(tr("Merge sources"))
                                .key("pdf-source-name")
                                .font(design.label())
                                .color(p.ink),
                        )
                        .child(
                            text(if count == 0 {
                                tr("No PDFs queued yet").to_owned()
                            } else {
                                format!(
                                    "{} {} · pages append in the order below",
                                    count,
                                    if count == 1 { "PDF" } else { "PDFs" }
                                )
                            })
                            .key("pdf-source-summary")
                            .font(design.caption())
                            .color(p.supporting)
                            .truncate(),
                        ),
                )
                .child(
                    quiet_button(
                        design,
                        "pdf-merge-from-library",
                        tr("Library"),
                        tr("From library"),
                    )
                    .disabled(locked)
                    .on_press(|s: &mut State| toggle_picker(s, PickerTarget::Merge)),
                )
                .child(
                    icon_text_button(
                        design,
                        "pdf-merge-add-file",
                        tr("Add PDFs to merge"),
                        "plus",
                        tr("Add PDFs…"),
                        true,
                    )
                    .disabled(locked)
                    .on_press(|s: &mut State, tx: &mut Tx| {
                        if s.pdf_tools.running.is_none() {
                            request_merge_files_picker(tx);
                        }
                    }),
                );
        }
        PdfToolKind::Images => {
            let count = s.images.len();
            bar = bar
                .child(icon("image", p.supporting, 18.0))
                .child(
                    col()
                        .grow(1.0)
                        .min_w(0.0)
                        .gap(1.0)
                        .child(
                            text(tr("Images to PDF"))
                                .key("pdf-source-name")
                                .font(design.label())
                                .color(p.ink),
                        )
                        .child(
                            text(if count == 0 {
                                tr("No images queued yet").to_owned()
                            } else {
                                format!(
                                    "{} {} · each becomes one page",
                                    count,
                                    if count == 1 { "image" } else { "images" }
                                )
                            })
                            .key("pdf-source-summary")
                            .font(design.caption())
                            .color(p.supporting)
                            .truncate(),
                        ),
                )
                .child(
                    icon_text_button(
                        design,
                        "pdf-images-add",
                        tr("Add images"),
                        "plus",
                        tr("Add images…"),
                        true,
                    )
                    .disabled(locked)
                    .on_press(|s: &mut State, tx: &mut Tx| {
                        if s.pdf_tools.running.is_none() {
                            request_image_files_picker(tx);
                        }
                    }),
                );
        }
        _ => {
            if let Some(source) = s.active_source() {
                let title = source.display_title();
                let summary = if source.loading && source.inspection.is_none() {
                    tr("Reading…").to_owned()
                } else if let Some(error) = &source.inspection_error {
                    error.clone()
                } else if let Some(inspection) = &source.inspection {
                    format!(
                        "{} {} · {}",
                        inspection.page_count,
                        if inspection.page_count == 1 {
                            tr("page")
                        } else {
                            tr("pages")
                        },
                        format_file_size(inspection.file_bytes)
                    )
                } else {
                    String::new()
                };
                let summary_color = if source.inspection_error.is_some() {
                    p.error
                } else {
                    p.supporting
                };
                let mut info = col()
                    .grow(1.0)
                    .min_w(0.0)
                    .gap(1.0)
                    .child(
                        row()
                            .w_full()
                            .gap(8.0)
                            .center_y()
                            .child(
                                text(title)
                                    .key("pdf-source-name")
                                    .font(design.label())
                                    .color(p.ink)
                                    .grow(1.0)
                                    .min_w(0.0)
                                    .truncate(),
                            )
                            .child(
                                text(summary)
                                    .key("pdf-source-summary")
                                    .font(design.caption())
                                    .color(summary_color)
                                    .truncate(),
                            ),
                    )
                    .child(
                        text(source.path.display().to_string())
                            .key("pdf-source-path")
                            .font(design.caption())
                            .color(p.muted)
                            .truncate(),
                    );
                if let Some(badges) = source_badges(s, design) {
                    info = info.child(badges);
                }
                bar = bar
                    .child(icon("document", p.supporting, 18.0))
                    .child(info)
                    .child(
                        quiet_button(
                            design,
                            "pdf-source-picker",
                            tr("Change source"),
                            tr("Change"),
                        )
                        .disabled(locked)
                        .on_press(|s: &mut State| toggle_picker(s, PickerTarget::Source)),
                    )
                    .child(
                        quiet_button(
                            design,
                            "pdf-source-choose-file",
                            tr("Choose another PDF"),
                            tr("Choose file…"),
                        )
                        .disabled(locked)
                        .on_press(|s: &mut State, tx: &mut Tx| {
                            if s.pdf_tools.running.is_none() {
                                request_pdf_source_picker(tx);
                            }
                        }),
                    );
            } else {
                bar = bar
                    .child(icon("document", p.supporting, 18.0))
                    .child(
                        col()
                            .grow(1.0)
                            .min_w(0.0)
                            .gap(1.0)
                            .child(
                                text(tr("No PDF selected"))
                                    .key("pdf-source-name")
                                    .font(design.label())
                                    .color(p.ink),
                            )
                            .child(
                                text(tr("Choose a PDF or pick one from your library. Every tool writes a new copy."))
                                    .key("pdf-source-summary")
                                    .font(design.caption())
                                    .color(p.supporting)
                                    .truncate(),
                            ),
                    )
                    .child(
                        quiet_button(design, "pdf-source-picker", tr("Pick from library"), tr("From library"))
                            .disabled(locked)
                            .on_press(|s: &mut State| toggle_picker(s, PickerTarget::Source)),
                    )
                    .child(
                        icon_text_button(
                            design,
                            "pdf-source-choose-file",
                            tr("Choose PDF"),
                            "plus",
                            tr("Choose PDF…"),
                            true,
                        )
                        .disabled(locked)
                        .on_press(|s: &mut State, tx: &mut Tx| {
                            if s.pdf_tools.running.is_none() {
                                request_pdf_source_picker(tx);
                            }
                        }),
                    );
            }
        }
    }
    bar
}

fn picker_panel(s: &PdfToolsState, design: &Design) -> El {
    let slot = col().key("pdf-picker-slot").w_full();
    let Some(target) = s.picker_target else {
        return slot;
    };
    let p = design.palette;
    let mut panel = col()
        .key("pdf-source-library-panel")
        .w_full()
        .gap(6.0)
        .px(16.0)
        .py(10.0)
        .fill(p.inset)
        .border_sides([0.0, 0.0, 0.0, 1.0], p.rule)
        .child(
            row()
                .w_full()
                .gap(8.0)
                .center_y()
                .child(
                    section_heading(
                        design,
                        if target == PickerTarget::Merge {
                            tr("Add from library").to_owned()
                        } else {
                            tr("Choose from library").to_owned()
                        },
                    )
                    .grow(1.0),
                )
                .child(
                    quiet_button(
                        design,
                        "pdf-source-picker-close",
                        tr("Close library list"),
                        tr("Close"),
                    )
                    .h(28.0)
                    .on_press(|s: &mut State| s.pdf_tools.picker_target = None),
                ),
        );
    if s.library_pdfs.is_empty() {
        panel = panel.child(
            text(tr(
                "No readable PDF attachments in your library yet. Use Choose file… instead.",
            ))
            .key("pdf-source-library-empty")
            .font(design.caption())
            .color(p.supporting)
            .wrap(),
        );
        return slot.child(panel);
    }
    let mut list = col().w_full().gap(2.0);
    for (index, item) in s.library_pdfs.iter().enumerate() {
        list = list.child(
            row()
                .key(format!("pdf-source-library-{index}"))
                .role("button")
                .label(item.title.clone())
                .description(item.path.display().to_string())
                .focusable(true)
                .press_on_return()
                .focus_ring(2.0, 2.0, p.focus)
                .w_full()
                .min_h(34.0)
                .px(8.0)
                .py(4.0)
                .gap(8.0)
                .center_y()
                .radius(3.0)
                .fill(p.quiet)
                .hover(p.selected)
                .on_press(move |s: &mut State| pick_library_pdf(s, index))
                .child(icon("document", p.supporting, 15.0))
                .child(
                    col()
                        .grow(1.0)
                        .min_w(0.0)
                        .gap(1.0)
                        .child(
                            text(item.title.clone())
                                .font(design.body())
                                .color(p.ink)
                                .truncate(),
                        )
                        .child(
                            text(item.path.display().to_string())
                                .font(design.caption())
                                .color(p.muted)
                                .truncate(),
                        ),
                ),
        );
    }
    slot.child(
        panel.child(
            col()
                .w_full()
                .max_h(188.0)
                .scroll(ScrollSpec {
                    stick_bottom: false,
                })
                .child(list),
        ),
    )
}

fn rail_selection_active(s: &PdfToolsState) -> bool {
    match s.tool {
        PdfToolKind::Pages => s.pages_action != PagesAction::Reorder,
        PdfToolKind::Watermark => s.watermark_scope == WatermarkScope::Selected,
        PdfToolKind::Signature => s.signature_scope == SignatureScope::Selected,
        _ => false,
    }
}

fn rail_row_page(s: &PdfToolsState, index: usize) -> u32 {
    if s.tool == PdfToolKind::Pages && s.pages_action == PagesAction::Reorder {
        s.reorder.get(index).copied().unwrap_or(index as u32)
    } else {
        index as u32
    }
}

fn page_rail(s: &State, design: &Design, width: f32, narrow: bool) -> El {
    let p = design.palette;
    let Some((_, inspection)) = s.pdf_tools.source_ready() else {
        return el();
    };
    let page_count = inspection.page_count;
    let pages = inspection.pages.clone();
    let locked = s.pdf_tools.running.is_some();
    let reorder =
        s.pdf_tools.tool == PdfToolKind::Pages && s.pdf_tools.pages_action == PagesAction::Reorder;
    let selection = rail_selection_active(&s.pdf_tools);
    let selected_count = s.pdf_tools.selected_pages.len();
    let previewing = s.pdf_tools.preview_page;
    let mut header = col().w_full().gap(6.0);
    let mut title_row = row()
        .w_full()
        .gap(6.0)
        .center_y()
        .child(
            section_heading(
                design,
                if reorder {
                    tr("New order")
                } else {
                    tr("Pages")
                },
            )
            .grow(1.0),
        )
        .child(
            text(page_count.to_string())
                .font(design.numeric())
                .color(p.muted),
        );
    if selection && !reorder {
        title_row = title_row
            .child(
                row()
                    .key("pdf-select-all")
                    .role("button")
                    .label(tr("Select all pages"))
                    .disabled(locked)
                    .focusable(!locked)
                    .press_on_return()
                    .focus_ring(2.0, 1.5, p.focus)
                    .h(28.0)
                    .px(7.0)
                    .center()
                    .radius(3.0)
                    .fill(p.quiet)
                    .hover(if locked { Color::TRANSPARENT } else { p.inset })
                    .on_press(|s: &mut State| select_all_pages(s))
                    .child(text(tr("All")).font(design.caption()).color(if locked {
                        p.muted
                    } else {
                        p.ink
                    })),
            )
            .child(
                row()
                    .key("pdf-select-clear")
                    .role("button")
                    .label(tr("Clear page selection"))
                    .disabled(locked || selected_count == 0)
                    .focusable(!locked && selected_count > 0)
                    .press_on_return()
                    .focus_ring(2.0, 1.5, p.focus)
                    .h(28.0)
                    .px(7.0)
                    .center()
                    .radius(3.0)
                    .fill(p.quiet)
                    .hover(if locked || selected_count == 0 {
                        Color::TRANSPARENT
                    } else {
                        p.inset
                    })
                    .on_press(|s: &mut State| clear_page_selection(s))
                    .child(text(tr("Clear")).font(design.caption()).color(
                        if locked || selected_count == 0 {
                            p.muted
                        } else {
                            p.ink
                        },
                    )),
            );
    }
    header = header.child(title_row);
    if reorder {
        header = header.child(
            text(tr("Move pages with the arrows"))
                .font(design.caption())
                .color(p.muted)
                .wrap(),
        );
    } else if selection {
        header = header.child(
            text(format!(
                "{} {}",
                selected_count,
                if selected_count == 1 {
                    tr("selected")
                } else {
                    tr("selected")
                }
            ))
            .key("pdf-pages-selection-summary")
            .font(design.caption())
            .color(if selected_count > 0 {
                p.supporting
            } else {
                p.muted
            }),
        );
    }
    let row_height = design.row_height().max(34.0) + 10.0;
    let rail_pages = pages;
    let rail_design = *design;
    let list = col()
        .key("pdf-page-list")
        .w_full()
        .growth(GrowthSpec::default())
        .virtual_rows(
            page_count as usize,
            row_height,
            move |s: &State, index| {
                Cow::Owned(format!(
                    "pdf-page-row-{}",
                    rail_row_page(&s.pdf_tools, index)
                ))
            },
            move |s: &State, index| {
                let page = rail_row_page(&s.pdf_tools, index);
                let selected = s.pdf_tools.selected_pages.contains(&page);
                let is_preview = previewing == page;
                let locked = s.pdf_tools.running.is_some();
                let p = rail_design.palette;
                let mut row_el = row()
                    .key(format!("pdf-page-row-{page}"))
                    .w_full()
                    .h(row_height)
                    .px(8.0)
                    .gap(6.0)
                    .center_y()
                    .radius(2.0)
                    .fill(if is_preview {
                        p.selected
                    } else {
                        Color::TRANSPARENT
                    })
                    .hover(p.inset)
                    .on_press(move |s: &mut State| preview_page(s, page));
                if reorder {
                    let position = s
                        .pdf_tools
                        .reorder
                        .iter()
                        .position(|candidate| *candidate == page)
                        .unwrap_or(index);
                    row_el = row_el
                        .child(
                            text(format!("{}", position + 1))
                                .font(rail_design.numeric())
                                .color(p.lead)
                                .w(18.0),
                        )
                        .child(
                            text(format!("Page {}", page + 1))
                                .font(if is_preview {
                                    rail_design.label()
                                } else {
                                    rail_design.body()
                                })
                                .color(p.ink)
                                .grow(1.0)
                                .truncate(),
                        )
                        .child(
                            mini_icon_button(
                                &rail_design,
                                format!("pdf-page-up-{page}"),
                                format!("Move page {} up", page + 1),
                                "arrow-up",
                                locked || position == 0,
                            )
                            .on_press(move |s: &mut State| move_page_in_order(s, page, -1)),
                        )
                        .child(
                            mini_icon_button(
                                &rail_design,
                                format!("pdf-page-down-{page}"),
                                format!("Move page {} down", page + 1),
                                "arrow-down",
                                locked || position + 1 >= page_count as usize,
                            )
                            .on_press(move |s: &mut State| move_page_in_order(s, page, 1)),
                        );
                } else {
                    if selection {
                        let mark = el()
                            .w(16.0)
                            .h(16.0)
                            .radius(3.0)
                            .border(1.0, if selected { p.action } else { p.strong_rule })
                            .fill(if selected {
                                p.action
                            } else {
                                Color::TRANSPARENT
                            })
                            .center()
                            .child(if selected {
                                icon("check", p.on_action, 10.0)
                            } else {
                                el()
                            });
                        row_el = row_el.child(
                            row()
                                .key(format!("pdf-page-select-{page}"))
                                .role("checkbox")
                                .label(format!("Select page {}", page + 1))
                                .checked(selected)
                                .disabled(locked)
                                .focusable(!locked)
                                .press_on_return()
                                .focus_ring(2.0, 2.0, p.focus)
                                .w(28.0)
                                .h(28.0)
                                .center()
                                .radius(3.0)
                                .hover(p.inset)
                                .on_press(move |s: &mut State| toggle_page(s, page))
                                .child(mark),
                        );
                    }
                    let info = rail_pages.get(page as usize);
                    let (display_w, display_h) = info
                        .map(|info| info.display_size())
                        .unwrap_or((595.0, 842.0));
                    let aspect = (display_w / display_h.max(1.0)).clamp(0.25, 4.0);
                    let glyph_h = 24.0;
                    let glyph_w = (glyph_h * aspect).clamp(12.0, 28.0);
                    row_el = row_el
                        .child(
                            el().w(28.0).h(28.0).center().child(
                                el().w(glyph_w)
                                    .h(glyph_h)
                                    .fill(Color::WHITE)
                                    .border(1.0, if is_preview { p.lead } else { p.rule }),
                            ),
                        )
                        .child(
                            col()
                                .grow(1.0)
                                .min_w(0.0)
                                .gap(1.0)
                                .child(
                                    text(format!("Page {}", page + 1))
                                        .font(if is_preview {
                                            rail_design.label()
                                        } else {
                                            rail_design.body()
                                        })
                                        .color(if locked { p.muted } else { p.ink })
                                        .truncate(),
                                )
                                .child(
                                    text(format!(
                                        "{:.0} × {:.0} pt{}",
                                        display_w,
                                        display_h,
                                        if info.is_some_and(|info| info.rotation != 0) {
                                            " · rotated"
                                        } else {
                                            ""
                                        }
                                    ))
                                    .font(rail_design.caption())
                                    .color(p.muted)
                                    .truncate(),
                                ),
                        );
                }
                row_el
            },
        );
    let rail_fill = p.quiet;
    if narrow {
        col()
            .key("pdf-page-rail")
            .w_full()
            .h(206.0)
            .min_h(0.0)
            .fill(rail_fill)
            .border_sides([0.0, 1.0, 0.0, 1.0], p.rule)
            .child(col().w_full().px(12.0).py(10.0).child(header))
            .child(
                col()
                    .key("pdf-page-list-scroll")
                    .w_full()
                    .grow(1.0)
                    .min_h(0.0)
                    .scroll(ScrollSpec {
                        stick_bottom: false,
                    })
                    .child(list),
            )
    } else {
        col()
            .key("pdf-page-rail")
            .w(width)
            .h_full()
            .min_h(0.0)
            .fill(rail_fill)
            .border_sides([0.0, 0.0, 1.0, 0.0], p.rule)
            .child(col().w_full().px(10.0).py(10.0).child(header))
            .child(
                col()
                    .key("pdf-page-list-scroll")
                    .w_full()
                    .grow(1.0)
                    .min_h(0.0)
                    .scroll(ScrollSpec {
                        stick_bottom: false,
                    })
                    .child(list),
            )
    }
}

fn fit_preview(page_w: f32, page_h: f32, max_w: f32, max_h: f32) -> (f32, f32) {
    let page_w = page_w.max(1.0);
    let page_h = page_h.max(1.0);
    let scale = (max_w / page_w).min(max_h / page_h).max(0.05);
    (
        (page_w * scale).round().max(1.0),
        (page_h * scale).round().max(1.0),
    )
}

fn preview_desk(design: &Design, child: El) -> El {
    let p = design.palette;
    col()
        .key("pdf-preview-desk")
        .w_full()
        .min_h(250.0)
        .py(20.0)
        .px(14.0)
        .center()
        .fill(p.desk)
        .radius(3.0)
        .border(1.0, p.rule)
        .child(child)
}

fn preview_empty_state(
    design: &Design,
    icon_name: &str,
    title: &str,
    caption: &str,
    actions: Vec<El>,
) -> El {
    let p = design.palette;
    let mut body = col()
        .w_full()
        .max_w(430.0)
        .center()
        .gap(9.0)
        .child(
            row()
                .w(46.0)
                .h(46.0)
                .center()
                .radius(23.0)
                .fill(p.quiet)
                .border(1.0, p.rule)
                .child(icon(icon_name, p.lead, 20.0)),
        )
        .child(
            text(title.to_owned())
                .role("heading")
                .level(3)
                .font(design.heading())
                .color(p.ink),
        )
        .child(
            text(caption.to_owned())
                .font(design.caption())
                .color(p.supporting)
                .wrap(),
        );
    if !actions.is_empty() {
        body = body.child(
            row()
                .gap(8.0)
                .flex_wrap()
                .justify_center()
                .children(actions),
        );
    }
    preview_desk(design, body)
}

fn empty_source_actions(design: &Design) -> Vec<El> {
    vec![
        icon_text_button(
            design,
            "pdf-empty-choose-file",
            tr("Choose PDF"),
            "plus",
            tr("Choose PDF…"),
            true,
        )
        .on_press(|s: &mut State, tx: &mut Tx| {
            if s.pdf_tools.running.is_none() {
                request_pdf_source_picker(tx);
            }
        }),
        quiet_button(
            design,
            "pdf-empty-library",
            tr("Pick from library"),
            tr("From library"),
        )
        .on_press(|s: &mut State| toggle_picker(s, PickerTarget::Source)),
    ]
}

fn ink_overlay_shape(
    ink: &NormalizedInk,
    width: f32,
    height: f32,
    stroke: f32,
    color: Color,
) -> Shape {
    let mut shape = Shape::new().view_box(width.max(1.0), height.max(1.0));
    for path in &ink.paths {
        let points: Vec<[f32; 2]> = path
            .iter()
            .map(|point| [point[0] * width, (1.0 - point[1]) * height])
            .collect();
        if points.len() >= 2 {
            shape = shape.stroke(points, stroke, color);
        } else if let Some(point) = points.first() {
            shape = shape.stroke(
                vec![*point, [point[0] + 0.4, point[1] + 0.15]],
                stroke,
                color,
            );
        }
    }
    shape
}

fn signature_preview_overlay(
    s: &PdfToolsState,
    _design: &Design,
    info: &studium_pdf::tools::PageInfo,
    scale: f32,
) -> Option<El> {
    if s.tool != PdfToolKind::Signature {
        return None;
    }
    let placement = SignaturePlacement {
        anchor: s.signature_anchor,
        width_fraction: s.signature_width_fraction,
    };
    match s.signature_mode {
        SignatureMode::Image => {
            let preview = s.signature_preview.as_ref()?;
            let aspect = preview.width as f32 / preview.height.max(1) as f32;
            let rect = info.stamp_rect(placement.anchor, placement.width_fraction, aspect);
            Some(
                el().key("pdf-preview-signature")
                    .absolute(rect.x * scale, rect.y * scale)
                    .size(
                        (rect.width * scale).max(1.0),
                        (rect.height * scale).max(1.0),
                    )
                    .pixels(&preview.pixels),
            )
        }
        SignatureMode::Draw => {
            let ink = normalize_ink_strokes(&s.signature_raw_paths, s.signature_pad_aspect);
            if ink.paths.is_empty() {
                return None;
            }
            let rect = info.stamp_rect(placement.anchor, placement.width_fraction, ink.aspect);
            let width = (rect.width * scale).max(1.0);
            let height = (rect.height * scale).max(1.0);
            let stroke = (height * 0.03).max(2.0);
            let shape =
                ink_overlay_shape(&ink, width, height, stroke, s.signature_ink_color.color());
            Some(
                canvas(shape)
                    .key("pdf-preview-signature")
                    .absolute(rect.x * scale, rect.y * scale)
                    .size(width, height),
            )
        }
    }
}

fn pdf_page_overlay(
    s: &PdfToolsState,
    design: &Design,
    info: &studium_pdf::tools::PageInfo,
    display_w: f32,
    display_h: f32,
) -> Option<El> {
    let (page_w_pt, _page_h_pt) = info.display_size();
    let scale = display_w / page_w_pt.max(1.0);
    match s.tool {
        PdfToolKind::Watermark => {
            let spec = build_watermark_spec(s);
            if spec.text.is_empty() || validate_watermark(&spec).is_err() {
                return None;
            }
            let font_size = (spec.size_pt * scale).clamp(7.0, 180.0);
            let style = TextStyle::new(font_size, 600.0)
                .family(rune::Family::Named(design.preset.sans_family()))
                .lh(font_size * 1.15);
            let color = Color::srgb(0x595961).alpha(spec.opacity.clamp(0.02, 1.0));
            let rotation = -(spec.angle_deg as f32).to_radians();
            Some(
                el().key("pdf-preview-watermark")
                    .absolute(0.0, 0.0)
                    .size(display_w, display_h)
                    .center()
                    .child(
                        text(spec.text.clone())
                            .font(style)
                            .color(color)
                            .rotate(rotation)
                            .origin(0.5, 0.5),
                    ),
            )
        }
        PdfToolKind::Signature => signature_preview_overlay(s, design, info, scale),
        _ => None,
    }
}

fn pdf_preview_content(s: &State, design: &Design, max_page_w: f32, max_h: f32) -> El {
    let p = design.palette;
    let tools = &s.pdf_tools;
    let showing_merge = tools.tool == PdfToolKind::Merge;
    let (source, inspection) = if showing_merge {
        match tools.merge_sources.iter().find_map(|source| {
            tools
                .usable_inspection(source)
                .map(|inspection| (source, inspection))
        }) {
            Some(found) => found,
            None => {
                let any_pending = tools
                    .merge_sources
                    .iter()
                    .any(|source| source.loading && source.inspection.is_none());
                if any_pending {
                    let body = col()
                        .gap(8.0)
                        .center()
                        .child(
                            text(tr("Reading sources…"))
                                .key("pdf-preview-loading")
                                .role("status")
                                .font(design.label())
                                .color(p.ink),
                        )
                        .child(caption_text(
                            design,
                            tr("Each PDF is checked before merging."),
                        ));
                    return col().w_full().gap(8.0).child(preview_desk(design, body));
                }
                let has_sources = !tools.merge_sources.is_empty();
                let body = preview_empty_state_slim(
                    design,
                    "merge",
                    if has_sources {
                        tr("These sources cannot be merged")
                    } else {
                        tr("Add at least two PDFs")
                    },
                    if has_sources {
                        tr(
                            "Encrypted, signed or unreadable PDFs are listed below. Remove them or add a different file.",
                        )
                    } else {
                        tr(
                            "Pages are appended top to bottom. Drag-free ordering uses the arrow buttons beside each source.",
                        )
                    },
                );
                return col().w_full().gap(8.0).child(preview_desk(design, body));
            }
        }
    } else {
        match tools.active_source() {
            None => {
                let body = preview_empty_state(
                    design,
                    "pages",
                    tr("Choose a PDF to begin"),
                    tr(
                        "PDF Tools builds new copies. The original file, its library record, attachments and annotations stay untouched.",
                    ),
                    empty_source_actions(design),
                );
                return col().w_full().gap(8.0).child(body);
            }
            Some(source) => {
                if source.loading && source.inspection.is_none() {
                    let body = col()
                        .gap(8.0)
                        .center()
                        .child(
                            text(format!("Reading {}…", source.display_title()))
                                .key("pdf-preview-loading")
                                .role("status")
                                .font(design.label())
                                .color(p.ink)
                                .wrap(),
                        )
                        .child(caption_text(
                            design,
                            tr("Checking the page count and document protection."),
                        ));
                    return col().w_full().gap(8.0).child(preview_desk(design, body));
                }
                if let Some(error) = &source.inspection_error {
                    let body = preview_empty_state(
                        design,
                        "document",
                        tr("Could not read this PDF"),
                        error,
                        vec![
                            quiet_button(
                                design,
                                "pdf-empty-choose-file",
                                tr("Choose another PDF"),
                                tr("Choose another PDF…"),
                            )
                            .on_press(|s: &mut State, tx: &mut Tx| {
                                if s.pdf_tools.running.is_none() {
                                    request_pdf_source_picker(tx);
                                }
                            }),
                        ],
                    );
                    return col().w_full().gap(8.0).child(body);
                }
                let Some(inspection) = source.inspection.as_ref() else {
                    let body = col().gap(8.0).center().child(
                        text(tr("Reading…"))
                            .key("pdf-preview-loading")
                            .role("status")
                            .font(design.label())
                            .color(p.ink),
                    );
                    return col().w_full().gap(8.0).child(preview_desk(design, body));
                };
                if let Some(blocking) = inspection.blocking_error() {
                    let title = if inspection.encrypted {
                        tr("This PDF is password-protected")
                    } else if inspection.signed {
                        tr("This PDF has a digital signature")
                    } else {
                        tr("This PDF cannot be edited safely")
                    };
                    let body = preview_empty_state(
                        design,
                        "lock",
                        title,
                        &blocking.to_string(),
                        vec![
                            quiet_button(
                                design,
                                "pdf-empty-choose-file",
                                tr("Choose another PDF"),
                                tr("Choose another PDF…"),
                            )
                            .on_press(|s: &mut State, tx: &mut Tx| {
                                if s.pdf_tools.running.is_none() {
                                    request_pdf_source_picker(tx);
                                }
                            }),
                        ],
                    );
                    return col()
                        .w_full()
                        .gap(8.0)
                        .child(body)
                        .child(
                            text(tr("PDF Tools never removes existing protection or invalidates a signature. Use an unlocked, unsigned copy instead."))
                                .font(design.caption())
                                .color(p.supporting)
                                .wrap(),
                        );
                }
                (source, inspection)
            }
        }
    };
    let page_count = inspection.page_count.max(1);
    let page = if showing_merge {
        0
    } else {
        tools.preview_page.min(page_count - 1)
    };
    let Some(info) = inspection.page_info(page) else {
        return el();
    };
    let (page_w, page_h) = info.display_size();
    let (display_w, display_h) = fit_preview(page_w, page_h, max_page_w, max_h);
    let mut page_el = el()
        .key("pdf-preview-page")
        .size(display_w, display_h)
        .fill(Color::WHITE)
        .border(1.0, p.rule)
        .shadow(6.0, 14.0, p.shadow);
    let has_bitmap = tools
        .preview_bitmap
        .as_ref()
        .is_some_and(|bitmap| same_path(&bitmap.path, &source.path) && bitmap.page == page);
    if has_bitmap {
        if let Some(bitmap) = tools.preview_bitmap.as_ref() {
            page_el = page_el.pixels(&bitmap.pixels);
        }
    } else {
        let (key, message, color) = if let Some(error) = &tools.preview_error {
            (
                "pdf-preview-error",
                format!("{}\n{error}", tr("Preview unavailable")),
                Color::srgb(0x9B2C2C),
            )
        } else {
            (
                "pdf-preview-loading",
                tr("Rendering preview…").to_owned(),
                Color::srgb(0x6B6B6B),
            )
        };
        page_el = page_el.child(
            col()
                .key(key)
                .role(if key == "pdf-preview-error" {
                    "alert"
                } else {
                    "status"
                })
                .absolute(0.0, 0.0)
                .w(display_w)
                .h(display_h)
                .center()
                .padding(10.0)
                .gap(6.0)
                .child(icon("document", color, 20.0))
                .child(text(message).font(design.caption()).color(color).wrap()),
        );
    }
    if !showing_merge {
        if let Some(overlay) = pdf_page_overlay(tools, design, info, display_w, display_h) {
            page_el = page_el.child(overlay);
        }
    }
    let caption = if showing_merge {
        format!(
            "{} · Page 1 of {} · {:.0} × {:.0} pt",
            tr("First source"),
            page_count,
            page_w,
            page_h
        )
    } else {
        format!(
            "Page {} of {} · {:.0} × {:.0} pt{}",
            page + 1,
            page_count,
            page_w,
            page_h,
            if info.rotation != 0 {
                format!(" · rotated {}°", info.rotation)
            } else {
                String::new()
            }
        )
    };
    col()
        .w_full()
        .gap(8.0)
        .child(preview_desk(design, page_el))
        .child(
            text(caption)
                .key("pdf-preview-caption")
                .font(design.caption())
                .color(p.muted)
                .wrap(),
        )
}

fn preview_empty_state_slim(design: &Design, icon_name: &str, title: &str, caption: &str) -> El {
    preview_empty_state(design, icon_name, title, caption, Vec::new())
}

fn images_preview_content(s: &State, design: &Design, max_page_w: f32, max_h: f32) -> El {
    let tools = &s.pdf_tools;
    if tools.images.is_empty() {
        let body = preview_empty_state(
            design,
            "image",
            tr("Add images to begin"),
            tr(
                "PNG, JPEG, WebP or GIF. Each image becomes one page in the new PDF; you can reorder pages before exporting.",
            ),
            vec![
                icon_text_button(
                    design,
                    "pdf-empty-add-images",
                    tr("Add images"),
                    "plus",
                    tr("Add images…"),
                    true,
                )
                .on_press(|s: &mut State, tx: &mut Tx| {
                    if s.pdf_tools.running.is_none() {
                        request_image_files_picker(tx);
                    }
                }),
            ],
        );
        return col().w_full().gap(8.0).child(body);
    }
    let index = tools
        .images_preview_index
        .min(tools.images.len().saturating_sub(1));
    let entry = &tools.images[index];
    let caption = match &entry.state {
        ImageEntryState::Pending => {
            let body = col().gap(8.0).center().child(
                text(tr("Reading image…"))
                    .key("pdf-preview-loading")
                    .role("status")
                    .font(design.label())
                    .color(design.palette.ink),
            );
            return col().w_full().gap(8.0).child(preview_desk(design, body));
        }
        ImageEntryState::Failed(error) => {
            let body = preview_empty_state(
                design,
                "image",
                tr("This image cannot be read"),
                error,
                Vec::new(),
            );
            return col().w_full().gap(8.0).child(body).child(
                text(tr("Remove it from the image list or add a different file."))
                    .font(design.caption())
                    .color(design.palette.supporting)
                    .wrap(),
            );
        }
        ImageEntryState::Ready {
            display_width,
            display_height,
            ..
        } => {
            let setup = match tools.images_fit {
                ImagePageFit::ImageSize => format!("Original size · {:.0} DPI", tools.images_dpi),
                ImagePageFit::A4 => format!("A4 · {:.0} pt margins", tools.images_margin_pt),
                ImagePageFit::Letter => {
                    format!("Letter · {:.0} pt margins", tools.images_margin_pt)
                }
            };
            format!(
                "Image {} of {} · {} × {} px · {}",
                index + 1,
                tools.images.len(),
                display_width,
                display_height,
                setup
            )
        }
    };
    col()
        .w_full()
        .gap(8.0)
        .child(preview_desk(design, {
            let ImageEntryState::Ready { preview, .. } = &tools.images[index].state else {
                unreachable!()
            };
            let options = ImageToPdfOptions {
                fit: tools.images_fit,
                dpi: tools.images_dpi,
                margin_pt: tools.images_margin_pt,
            };
            let ImageEntryState::Ready {
                display_width,
                display_height,
                ..
            } = &tools.images[index].state
            else {
                unreachable!()
            };
            let (page_w, page_h, draw_x, draw_y, draw_w, draw_h) =
                image_page_layout(*display_width, *display_height, &options);
            let (display_w, display_h) = fit_preview(page_w, page_h, max_page_w, max_h);
            let scale = display_w / page_w.max(1.0);
            el().key("pdf-preview-page")
                .size(display_w, display_h)
                .fill(Color::WHITE)
                .border(1.0, design.palette.rule)
                .shadow(6.0, 14.0, design.palette.shadow)
                .child(
                    el().key("pdf-preview-image")
                        .absolute(draw_x * scale, draw_y * scale)
                        .size((draw_w * scale).max(1.0), (draw_h * scale).max(1.0))
                        .pixels(&preview.pixels),
                )
        }))
        .child(
            text(caption)
                .key("pdf-preview-caption")
                .font(design.caption())
                .color(design.palette.muted)
                .wrap(),
        )
}

fn preview_panel(s: &State, design: &Design, available_w: f32, max_h: f32) -> El {
    let max_page_w = (available_w - 64.0).clamp(180.0, 560.0);
    let content = if s.pdf_tools.tool == PdfToolKind::Images {
        images_preview_content(s, design, max_page_w, max_h)
    } else {
        pdf_preview_content(s, design, max_page_w, max_h)
    };
    col()
        .key("pdf-preview")
        .w_full()
        .px(16.0)
        .pt(12.0)
        .gap(8.0)
        .child(content)
}

fn signature_pad(s: &State, design: &Design) -> El {
    let p = design.palette;
    let tools = &s.pdf_tools;
    let aspect = tools.signature_pad_aspect.clamp(0.5, 6.0);
    let ink_color = tools.signature_ink_color.color();
    let mut shape = Shape::new().view_box(aspect, 1.0);
    let mut has_strokes = false;
    for path in &tools.signature_raw_paths {
        let points: Vec<[f32; 2]> = path.iter().map(|pt| [pt[0] * aspect, pt[1]]).collect();
        if points.len() >= 2 {
            shape = shape.stroke(points, 2.4, ink_color);
            has_strokes = true;
        } else if let Some(point) = points.first() {
            shape = shape.stroke(
                vec![*point, [point[0] + 0.004, point[1] + 0.003]],
                2.4,
                ink_color,
            );
            has_strokes = true;
        }
    }
    let mut pad = el()
        .key("pdf-signature-pad")
        .role("img")
        .label(tr("Signature drawing pad"))
        .description(tr("Drag to draw your signature."))
        .w_full()
        .h(150.0)
        .fill(Color::WHITE)
        .border(1.0, p.strong_rule)
        .radius(3.0)
        .cursor(Cursor::Crosshair)
        .touch_drags_at_once()
        .on_drag(|s: &mut State, drag: &mut Drag, tx: &mut Tx| signature_drag(s, drag, tx))
        .child(canvas(shape).key("pdf-signature-pad-ink").pin(
            Some(0.0),
            Some(0.0),
            Some(0.0),
            Some(0.0),
        ));
    if !has_strokes {
        pad = pad.child(
            text(tr("Draw your signature here"))
                .absolute(16.0, 64.0)
                .font(design.body())
                .color(Color::srgb(0x8A8A8A)),
        );
    }
    pad
}

fn signature_options(s: &State, design: &Design) -> Vec<El> {
    let p = design.palette;
    let tools = &s.pdf_tools;
    let locked = tools.running.is_some();
    let mut sections = Vec::new();
    let mut method = radio_group(design, "pdf-signature-method", tr("Signature method"));
    method = method
        .child(
            choice_chip(
                design,
                "pdf-signature-mode-image",
                tr("Upload image"),
                tools.signature_mode == SignatureMode::Image,
                locked,
            )
            .on_press(|s: &mut State| {
                if s.pdf_tools.running.is_none() {
                    s.pdf_tools.signature_mode = SignatureMode::Image;
                }
            }),
        )
        .child(
            choice_chip(
                design,
                "pdf-signature-mode-draw",
                tr("Draw signature"),
                tools.signature_mode == SignatureMode::Draw,
                locked,
            )
            .on_press(|s: &mut State| {
                if s.pdf_tools.running.is_none() {
                    s.pdf_tools.signature_mode = SignatureMode::Draw;
                }
            }),
        );
    sections.push(options_section(design, tr("Method"), method));
    match tools.signature_mode {
        SignatureMode::Image => {
            let mut body = col().w_full().gap(8.0);
            if tools.signature_loading && tools.signature_preview.is_none() {
                body = body.child(
                    row()
                        .key("pdf-signature-loading")
                        .role("status")
                        .w_full()
                        .gap(10.0)
                        .center_y()
                        .padding(12.0)
                        .fill(p.quiet)
                        .border(1.0, p.rule)
                        .radius(3.0)
                        .child(icon("image", p.muted, 18.0))
                        .child(
                            text(tr("Reading image…"))
                                .font(design.body())
                                .color(p.supporting),
                        ),
                );
            } else if let Some(error) = &tools.signature_error {
                body = body
                    .child(
                        text(error.clone())
                            .key("pdf-signature-error")
                            .role("alert")
                            .font(design.caption())
                            .color(p.error)
                            .wrap(),
                    )
                    .child(
                        row()
                            .gap(6.0)
                            .child(
                                quiet_button(
                                    design,
                                    "pdf-signature-choose-image",
                                    tr("Choose signature image"),
                                    tr("Choose another image…"),
                                )
                                .disabled(locked)
                                .on_press(
                                    |s: &mut State, tx: &mut Tx| {
                                        if s.pdf_tools.running.is_none() {
                                            start_signature_picker(tx);
                                        }
                                    },
                                ),
                            )
                            .child(
                                quiet_button(
                                    design,
                                    "pdf-signature-remove-image",
                                    tr("Remove signature image"),
                                    tr("Remove"),
                                )
                                .disabled(locked)
                                .on_press(|s: &mut State| remove_signature_image(s)),
                            ),
                    );
            } else if let Some(preview) = &tools.signature_preview {
                let max_w = 180.0;
                let max_h = 56.0;
                let scale = (max_w / preview.width.max(1) as f32)
                    .min(max_h / preview.height.max(1) as f32)
                    .min(1.0)
                    .max(0.05);
                let thumb_w = (preview.width as f32 * scale).max(1.0);
                let thumb_h = (preview.height as f32 * scale).max(1.0);
                body = body.child(
                    row()
                        .w_full()
                        .gap(10.0)
                        .padding(10.0)
                        .radius(3.0)
                        .fill(p.quiet)
                        .border(1.0, p.rule)
                        .center_y()
                        .child(
                            row()
                                .w(196.0)
                                .h(72.0)
                                .center()
                                .fill(Color::WHITE)
                                .border(1.0, p.rule)
                                .radius(2.0)
                                .child(el().size(thumb_w, thumb_h).pixels(&preview.pixels)),
                        )
                        .child(
                            col()
                                .grow(1.0)
                                .min_w(0.0)
                                .gap(4.0)
                                .child(
                                    text(
                                        tools
                                            .signature_path
                                            .as_ref()
                                            .map(|path| file_name_of(path))
                                            .unwrap_or_else(|| tr("Signature image").to_owned()),
                                    )
                                    .font(design.label())
                                    .color(p.ink)
                                    .truncate(),
                                )
                                .child(
                                    text(format!(
                                        "{} × {} px{}",
                                        preview.width,
                                        preview.height,
                                        if tools.signature_loading {
                                            format!(" · {}", tr("updating…"))
                                        } else {
                                            String::new()
                                        }
                                    ))
                                    .font(design.caption())
                                    .color(p.muted),
                                )
                                .child(
                                    row()
                                        .gap(4.0)
                                        .flex_wrap()
                                        .child(
                                            quiet_button(
                                                design,
                                                "pdf-signature-choose-image",
                                                tr("Replace signature image"),
                                                tr("Replace…"),
                                            )
                                            .disabled(locked)
                                            .h(28.0)
                                            .px(8.0)
                                            .on_press(
                                                |s: &mut State, tx: &mut Tx| {
                                                    if s.pdf_tools.running.is_none() {
                                                        start_signature_picker(tx);
                                                    }
                                                },
                                            ),
                                        )
                                        .child(
                                            quiet_button(
                                                design,
                                                "pdf-signature-remove-image",
                                                tr("Remove signature image"),
                                                tr("Remove"),
                                            )
                                            .disabled(locked)
                                            .h(28.0)
                                            .px(8.0)
                                            .on_press(|s: &mut State| remove_signature_image(s)),
                                        ),
                                ),
                        ),
                );
            } else {
                body = body.child(
                    col()
                        .w_full()
                        .gap(8.0)
                        .center()
                        .padding(14.0)
                        .radius(3.0)
                        .fill(p.quiet)
                        .border(1.0, p.rule)
                        .child(icon("image", p.muted, 22.0))
                        .child(
                            text(tr("PNG, JPEG, WebP or GIF. Transparent images keep their transparency."))
                                .font(design.caption())
                                .color(p.supporting)
                                .wrap(),
                        )
                        .child(
                            quiet_button(
                                design,
                                "pdf-signature-choose-image",
                                tr("Choose signature image"),
                                tr("Choose image…"),
                            )
                            .disabled(locked)
                            .on_press(|s: &mut State, tx: &mut Tx| {
                                if s.pdf_tools.running.is_none() {
                                    start_signature_picker(tx);
                                }
                            }),
                        ),
                );
            }
            body = body.child(
                checkbox_control(
                    design,
                    "pdf-signature-remove-white",
                    tr("Remove white background"),
                    tools.signature_remove_white,
                    locked,
                )
                .on_press(|s: &mut State| toggle_signature_white_removal(s)),
            );
            body = body.child(caption_text(
                design,
                tr("Near-white pixels become transparent so the mark can sit over text and rules."),
            ));
            sections.push(options_section(design, tr("Image"), body));
        }
        SignatureMode::Draw => {
            let mut body = col().w_full().gap(8.0);
            body = body.child(signature_pad(s, design));
            let has_ink = !tools.signature_raw_paths.is_empty();
            body = body.child(
                row()
                    .w_full()
                    .gap(8.0)
                    .center_y()
                    .child(
                        caption_text(
                            design,
                            tr("Draw with a mouse or trackpad. Strokes are trimmed and saved as vector ink."),
                        )
                        .grow(1.0),
                    )
                    .child(
                        quiet_button(design, "pdf-signature-clear", tr("Clear signature"), tr("Clear"))
                            .disabled(locked || !has_ink)
                            .h(28.0)
                            .on_press(|s: &mut State| clear_signature_ink(s)),
                    ),
            );
            let mut ink_row = radio_group(design, "pdf-signature-ink", tr("Ink colour"));
            for color in [SignatureInkColor::Black, SignatureInkColor::Blue] {
                let selected = tools.signature_ink_color == color;
                ink_row = ink_row.child(
                    choice_chip(
                        design,
                        format!("pdf-signature-ink-{}", color.key()),
                        match color {
                            SignatureInkColor::Black => tr("Black ink"),
                            SignatureInkColor::Blue => tr("Blue ink"),
                        },
                        selected,
                        locked,
                    )
                    .on_press(move |s: &mut State| {
                        if s.pdf_tools.running.is_none() {
                            s.pdf_tools.signature_ink_color = color;
                        }
                    }),
                );
            }
            body = body.child(
                col()
                    .w_full()
                    .gap(6.0)
                    .child(text(tr("Ink")).font(design.caption()).color(p.supporting))
                    .child(ink_row),
            );
            sections.push(options_section(design, tr("Draw"), body));
        }
    }
    let mut grid = col()
        .key("pdf-signature-anchor-grid")
        .role("radiogroup")
        .label(tr("Signature position"))
        .focus_group()
        .focus_follows()
        .w_full()
        .gap(4.0);
    let anchor_rows: [[StampAnchor; 3]; 3] = [
        [
            StampAnchor::TopLeft,
            StampAnchor::TopCenter,
            StampAnchor::TopRight,
        ],
        [
            StampAnchor::MiddleLeft,
            StampAnchor::Center,
            StampAnchor::MiddleRight,
        ],
        [
            StampAnchor::BottomLeft,
            StampAnchor::BottomCenter,
            StampAnchor::BottomRight,
        ],
    ];
    for (row_index, anchors) in anchor_rows.iter().enumerate() {
        let mut anchor_row = row().w_full().gap(4.0);
        for (col_index, anchor) in anchors.iter().enumerate() {
            let anchor = *anchor;
            let selected = tools.signature_anchor == anchor;
            let dot_x = match col_index {
                0 => 4.0,
                1 => 10.0,
                _ => 16.0,
            };
            let dot_y = match row_index {
                0 => 4.0,
                1 => 8.5,
                _ => 12.0,
            };
            let glyph = el()
                .w(26.0)
                .h(18.0)
                .fill(Color::WHITE)
                .border(1.0, if selected { p.lead } else { p.rule })
                .child(el().absolute(dot_x, dot_y).w(7.0).h(2.5).fill(if selected {
                    p.action
                } else {
                    p.muted
                }));
            anchor_row = anchor_row.child(
                row()
                    .key(format!("pdf-signature-anchor-{}", anchor_slug(anchor)))
                    .role("radio")
                    .label(anchor.label())
                    .description(tr("Place the signature here"))
                    .checked(selected)
                    .disabled(locked)
                    .focusable(!locked)
                    .focus_selected(selected && !locked)
                    .press_on_return()
                    .focus_ring(2.0, 2.0, p.focus)
                    .grow(1.0)
                    .h(34.0)
                    .center()
                    .radius(3.0)
                    .fill(if selected { p.selected } else { p.quiet })
                    .border(1.0, if selected { p.lead } else { p.rule })
                    .hover(if locked { Color::TRANSPARENT } else { p.inset })
                    .on_press(move |s: &mut State| {
                        if s.pdf_tools.running.is_none() {
                            s.pdf_tools.signature_anchor = anchor;
                        }
                    })
                    .child(glyph),
            );
        }
        grid = grid.child(anchor_row);
    }
    let mut placement = col().w_full().gap(8.0);
    placement = placement.child(grid).child(
        text(format!(
            "{} · {}",
            tr("Position"),
            tools.signature_anchor.label()
        ))
        .key("pdf-signature-anchor-caption")
        .font(design.caption())
        .color(p.muted),
    );
    let mut sizes = radio_group(design, "pdf-signature-size", tr("Signature size"));
    for (fraction, key, label) in [
        (0.20_f32, "20", tr("Compact · 20%")),
        (0.28_f32, "28", tr("Standard · 28%")),
        (0.42_f32, "42", tr("Large · 42%")),
    ] {
        let selected = (tools.signature_width_fraction - fraction).abs() < 0.005;
        sizes = sizes.child(
            choice_chip(
                design,
                format!("pdf-signature-width-{key}"),
                label,
                selected,
                locked,
            )
            .on_press(move |s: &mut State| {
                if s.pdf_tools.running.is_none() {
                    s.pdf_tools.signature_width_fraction = fraction;
                }
            }),
        );
    }
    placement = placement
        .child(el().w_full().h(1.0).fill(p.rule))
        .child(text(tr("Size")).font(design.caption()).color(p.supporting))
        .child(sizes)
        .child(caption_text(
            design,
            tr("Size is a share of the page width; the mark keeps its proportions."),
        ));
    sections.push(options_section(design, tr("Placement"), placement));
    let mut pages = radio_group(design, "pdf-signature-pages", tr("Signature pages"));
    pages = pages
        .child(
            choice_chip(
                design,
                "pdf-signature-scope-all",
                tr("All pages"),
                tools.signature_scope == SignatureScope::All,
                locked,
            )
            .on_press(|s: &mut State| set_signature_scope(s, SignatureScope::All)),
        )
        .child(
            choice_chip(
                design,
                "pdf-signature-scope-selected",
                tr("Selected pages"),
                tools.signature_scope == SignatureScope::Selected,
                locked,
            )
            .on_press(|s: &mut State| set_signature_scope(s, SignatureScope::Selected)),
        );
    let mut pages_col = col().w_full().gap(6.0).child(pages);
    if tools.signature_scope == SignatureScope::Selected {
        pages_col = pages_col.child(
            text(format!(
                "{}",
                tr("Use the checkboxes in the page list to choose pages.")
            ))
            .font(design.caption())
            .color(p.supporting)
            .wrap(),
        );
    }
    sections.push(options_section(design, tr("Pages"), pages_col));
    sections.push(note_block(
        design,
        "pdf-signature-note",
        "signature",
        tr("A signature here is a visual mark placed on the pages, not a cryptographic digital signature."),
    ));
    sections
}

fn merge_options(s: &State, design: &Design) -> Vec<El> {
    let p = design.palette;
    let tools = &s.pdf_tools;
    let locked = tools.running.is_some();
    let mut list = col().key("pdf-merge-list").w_full().gap(4.0);
    if tools.merge_sources.is_empty() {
        list = list.child(
            col()
                .key("pdf-merge-empty")
                .w_full()
                .gap(6.0)
                .padding(14.0)
                .radius(3.0)
                .fill(p.quiet)
                .border(1.0, p.rule)
                .child(icon("merge", p.muted, 20.0))
                .child(
                    text(tr(
                        "No PDFs queued yet. Add two or more PDFs from files or your library.",
                    ))
                    .font(design.caption())
                    .color(p.supporting)
                    .wrap(),
                ),
        );
    }
    for (index, source) in tools.merge_sources.iter().enumerate() {
        let file_name = file_name_of(&source.path);
        let title = source.display_title();
        let mut caption_bits: Vec<String> = Vec::new();
        if title != file_name {
            caption_bits.push(file_name.clone());
        }
        let mut error_text: Option<String> = None;
        if source.loading && source.inspection.is_none() {
            caption_bits.push(tr("Reading…").to_owned());
        } else if let Some(error) = &source.inspection_error {
            error_text = Some(error.clone());
        } else if let Some(inspection) = &source.inspection {
            caption_bits.push(format!(
                "{} {} · {}",
                inspection.page_count,
                if inspection.page_count == 1 {
                    tr("page")
                } else {
                    tr("pages")
                },
                format_file_size(inspection.file_bytes)
            ));
            if let Some(blocking) = inspection.blocking_error() {
                error_text = Some(blocking.to_string());
            }
        }
        let row_el = row()
            .key(format!("pdf-merge-row-{index}"))
            .w_full()
            .min_h(44.0)
            .px(8.0)
            .py(4.0)
            .gap(8.0)
            .center_y()
            .radius(3.0)
            .fill(p.quiet)
            .border(1.0, p.rule)
            .child(
                text(format!("{}", index + 1))
                    .font(design.numeric())
                    .color(p.lead)
                    .w(18.0),
            )
            .child(icon("document", p.supporting, 15.0))
            .child(
                col()
                    .grow(1.0)
                    .min_w(0.0)
                    .gap(1.0)
                    .child(text(title).font(design.body()).color(p.ink).truncate())
                    .child(if let Some(error) = error_text {
                        text(error).font(design.caption()).color(p.error).truncate()
                    } else {
                        text(caption_bits.join(" · "))
                            .font(design.caption())
                            .color(p.muted)
                            .truncate()
                    }),
            )
            .child(
                mini_icon_button(
                    design,
                    format!("pdf-merge-up-{index}"),
                    format!("Move source {} up", index + 1),
                    "arrow-up",
                    locked || index == 0,
                )
                .on_press(move |s: &mut State| move_merge_source(s, index, -1)),
            )
            .child(
                mini_icon_button(
                    design,
                    format!("pdf-merge-down-{index}"),
                    format!("Move source {} down", index + 1),
                    "arrow-down",
                    locked || index + 1 >= tools.merge_sources.len(),
                )
                .on_press(move |s: &mut State| move_merge_source(s, index, 1)),
            )
            .child(
                mini_icon_button(
                    design,
                    format!("pdf-merge-remove-{index}"),
                    format!("Remove source {}", index + 1),
                    "close",
                    locked,
                )
                .on_press(move |s: &mut State| remove_merge_source(s, index)),
            );
        list = list.child(row_el);
    }
    vec![options_section(
        design,
        tr("Documents in order"),
        col()
            .w_full()
            .gap(8.0)
            .child(caption_text(
                design,
                tr("Pages are appended from top to bottom. Use the arrows to change the order."),
            ))
            .child(list),
    )]
}

fn pages_options(s: &State, design: &Design) -> Vec<El> {
    let tools = &s.pdf_tools;
    let locked = tools.running.is_some();
    let mut action = radio_group(design, "pdf-pages-action", tr("Page action"));
    for pages_action in [
        PagesAction::Extract,
        PagesAction::Delete,
        PagesAction::Reorder,
    ] {
        let selected = tools.pages_action == pages_action;
        action = action.child(
            choice_chip(
                design,
                format!("pdf-pages-action-{}", pages_action.key()),
                pages_action.label(),
                selected,
                locked,
            )
            .on_press(move |s: &mut State| set_pages_action(s, pages_action)),
        );
    }
    let mut body = col().w_full().gap(8.0).child(action).child(
        text(tools.pages_action.caption())
            .key("pdf-pages-action-caption")
            .font(design.caption())
            .color(design.palette.supporting)
            .wrap(),
    );
    if tools.pages_action == PagesAction::Reorder {
        let order_text = if tools.reorder.len() > 24 {
            format!(
                "{}…",
                tools
                    .reorder
                    .iter()
                    .take(24)
                    .map(|p| (p + 1).to_string())
                    .collect::<Vec<_>>()
                    .join(" → ")
            )
        } else {
            tools
                .reorder
                .iter()
                .map(|p| (p + 1).to_string())
                .collect::<Vec<_>>()
                .join(" → ")
        };
        body = body.child(
            text(format!("{}: {}", tr("New order"), order_text))
                .key("pdf-pages-order-summary")
                .font(design.caption())
                .color(design.palette.muted)
                .wrap(),
        );
    }
    vec![options_section(design, tr("Action"), body)]
}

fn split_options(s: &State, design: &Design) -> Vec<El> {
    let p = design.palette;
    let tools = &s.pdf_tools;
    let locked = tools.running.is_some();
    let mut choices = radio_group(design, "pdf-split-choice", tr("How to split"));
    choices = choices
        .child(
            choice_chip(
                design,
                "pdf-split-every",
                tr("Every page"),
                tools.split_choice == SplitChoice::EveryPage,
                locked,
            )
            .on_press(|s: &mut State| set_split_choice(s, SplitChoice::EveryPage)),
        )
        .child(
            choice_chip(
                design,
                "pdf-split-ranges",
                tr("Custom ranges"),
                tools.split_choice == SplitChoice::Ranges,
                locked,
            )
            .on_press(|s: &mut State| set_split_choice(s, SplitChoice::Ranges)),
        );
    let mut body = col().w_full().gap(8.0).child(choices).child(caption_text(
        design,
        if tools.split_choice == SplitChoice::EveryPage {
            tr("Creates one PDF for each page of the source.")
        } else {
            tr("Creates one PDF for each range you enter.")
        },
    ));
    if tools.split_choice == SplitChoice::Ranges {
        body = body
            .child(
                text(tr("Page ranges"))
                    .font(design.caption())
                    .color(p.supporting),
            )
            .child(
                text_field_el(
                    design,
                    &tools.split_ranges,
                    "pdf-split-range-input",
                    tr("Page ranges"),
                    "1-3, 5, 8-10",
                    locked,
                )
                .on_edit(|s: &mut State| &mut s.pdf_tools.split_ranges),
            )
            .child(caption_text(
                design,
                tr("Separate ranges with commas or spaces, like 1-3, 5. Pages are numbered from 1."),
            ));
        if let Some((_, inspection)) = tools.source_ready() {
            if let Ok(ranges) = parse_page_ranges(&tools.split_ranges.text, inspection.page_count) {
                if !ranges.is_empty() {
                    let mut parsed = col().w_full().gap(3.0);
                    for (index, range) in ranges.iter().take(6).enumerate() {
                        parsed = parsed.child(
                            text(format!("{}. {}", index + 1, range.label()))
                                .font(design.caption())
                                .color(p.supporting),
                        );
                    }
                    if ranges.len() > 6 {
                        parsed = parsed.child(
                            text(format!("+ {} {}", ranges.len() - 6, tr("more")))
                                .font(design.caption())
                                .color(p.muted),
                        );
                    }
                    body = body.child(parsed);
                }
            }
        }
    }
    vec![options_section(design, tr("Split"), body)]
}

fn compress_options(s: &State, design: &Design) -> Vec<El> {
    let tools = &s.pdf_tools;
    let locked = tools.running.is_some();
    let mut cards = col()
        .key("pdf-compress-mode")
        .role("radiogroup")
        .label(tr("Compression mode"))
        .focus_group()
        .focus_follows()
        .w_full()
        .gap(6.0);
    cards = cards
        .child(
            radio_card(
                design,
                "pdf-compress-lossless",
                tr("Lossless structure"),
                tr("Recompress streams and prune unused objects. Text stays text and images are untouched."),
                !tools.compress_reduce_images,
                locked,
            )
            .on_press(|s: &mut State| {
                if s.pdf_tools.running.is_none() {
                    s.pdf_tools.compress_reduce_images = false;
                }
            }),
        )
        .child(
            radio_card(
                design,
                "pdf-compress-images",
                tr("Reduce images"),
                tr("Also limit image dimensions and re-encode them as JPEG. Lossy, but usually much smaller."),
                tools.compress_reduce_images,
                locked,
            )
            .on_press(|s: &mut State| {
                if s.pdf_tools.running.is_none() {
                    s.pdf_tools.compress_reduce_images = true;
                }
            }),
        );
    let mut children = vec![cards];
    if tools.compress_reduce_images {
        let mut edges = radio_group(design, "pdf-compress-edges", tr("Maximum image edge"));
        for edge in [1600_u32, 2200, 3200] {
            edges = edges.child(
                choice_chip(
                    design,
                    format!("pdf-compress-edge-{edge}"),
                    format!("{edge} px"),
                    tools.compress_max_edge == edge,
                    locked,
                )
                .on_press(move |s: &mut State| {
                    if s.pdf_tools.running.is_none() {
                        s.pdf_tools.compress_max_edge = edge;
                    }
                }),
            );
        }
        let mut qualities = radio_group(design, "pdf-compress-qualities", tr("JPEG quality"));
        for quality in [70_u8, 82, 92] {
            let label = match quality {
                70 => tr("70 · smaller"),
                82 => tr("82 · balanced"),
                _ => tr("92 · sharper"),
            };
            qualities = qualities.child(
                choice_chip(
                    design,
                    format!("pdf-compress-quality-{quality}"),
                    label,
                    tools.compress_jpeg_quality == quality,
                    locked,
                )
                .on_press(move |s: &mut State| {
                    if s.pdf_tools.running.is_none() {
                        s.pdf_tools.compress_jpeg_quality = quality;
                    }
                }),
            );
        }
        children.push(
            col()
                .w_full()
                .gap(6.0)
                .child(
                    text(tr("Longest image edge"))
                        .font(design.caption())
                        .color(design.palette.supporting),
                )
                .child(edges)
                .child(
                    text(tr("JPEG quality"))
                        .font(design.caption())
                        .color(design.palette.supporting),
                )
                .child(qualities)
                .child(caption_text(
                    design,
                    tr("Lower quality shrinks more but can soften fine detail."),
                )),
        );
    }
    children.push(note_block(
        design,
        "pdf-compress-note",
        "compress",
        tr("If no smaller copy results, nothing is written and the original stays as it is."),
    ));
    vec![options_section(
        design,
        tr("Compression"),
        col().w_full().gap(10.0).children(children),
    )]
}

fn watermark_options(s: &State, design: &Design) -> Vec<El> {
    let tools = &s.pdf_tools;
    let locked = tools.running.is_some();
    let mut sections = Vec::new();
    let text_col = col()
        .w_full()
        .gap(6.0)
        .child(
            text(tr("Text"))
                .font(design.caption())
                .color(design.palette.supporting),
        )
        .child(
            text_field_el(
                design,
                &tools.watermark_text,
                "pdf-watermark-text",
                tr("Watermark text"),
                "DRAFT",
                locked,
            )
            .on_edit(|s: &mut State| &mut s.pdf_tools.watermark_text),
        )
        .child(caption_text(
            design,
            tr("Latin letters, digits and common punctuation (Helvetica). Up to 160 characters."),
        ));
    sections.push(options_section(design, tr("Text"), text_col));
    let mut look = col().w_full().gap(10.0);
    let mut sizes = radio_group(design, "pdf-watermark-sizes", tr("Watermark size"));
    for (size, key, label) in [
        (36.0_f32, "36", tr("Small · 36 pt")),
        (52.0_f32, "52", tr("Standard · 52 pt")),
        (80.0_f32, "80", tr("Large · 80 pt")),
    ] {
        sizes = sizes.child(
            choice_chip(
                design,
                format!("pdf-watermark-size-{key}"),
                label,
                (tools.watermark_size_pt - size).abs() < 0.01,
                locked,
            )
            .on_press(move |s: &mut State| {
                if s.pdf_tools.running.is_none() {
                    s.pdf_tools.watermark_size_pt = size;
                }
            }),
        );
    }
    let mut opacities = radio_group(design, "pdf-watermark-opacities", tr("Watermark opacity"));
    for (opacity, key, label) in [
        (0.10_f32, "10", tr("Light · 10%")),
        (0.14_f32, "14", tr("Balanced · 14%")),
        (0.24_f32, "24", tr("Strong · 24%")),
    ] {
        opacities = opacities.child(
            choice_chip(
                design,
                format!("pdf-watermark-opacity-{key}"),
                label,
                (tools.watermark_opacity - opacity).abs() < 0.004,
                locked,
            )
            .on_press(move |s: &mut State| {
                if s.pdf_tools.running.is_none() {
                    s.pdf_tools.watermark_opacity = opacity;
                }
            }),
        );
    }
    let mut angles = radio_group(design, "pdf-watermark-angles", tr("Watermark angle"));
    for (angle, key, label) in [
        (45.0_f32, "45", tr("Diagonal · 45°")),
        (0.0_f32, "0", tr("Horizontal · 0°")),
        (-45.0_f32, "neg45", tr("Reverse · −45°")),
    ] {
        angles = angles.child(
            choice_chip(
                design,
                format!("pdf-watermark-angle-{key}"),
                label,
                (tools.watermark_angle_deg - angle).abs() < 0.01,
                locked,
            )
            .on_press(move |s: &mut State| {
                if s.pdf_tools.running.is_none() {
                    s.pdf_tools.watermark_angle_deg = angle;
                }
            }),
        );
    }
    for (label, row_el) in [
        (tr("Size"), sizes),
        (tr("Opacity"), opacities),
        (tr("Angle"), angles),
    ] {
        look = look
            .child(
                text(label)
                    .font(design.caption())
                    .color(design.palette.supporting),
            )
            .child(row_el);
    }
    sections.push(options_section(design, tr("Look"), look));
    let mut scopes = radio_group(design, "pdf-watermark-pages", tr("Watermark pages"));
    scopes = scopes
        .child(
            choice_chip(
                design,
                "pdf-watermark-scope-all",
                tr("All pages"),
                tools.watermark_scope == WatermarkScope::All,
                locked,
            )
            .on_press(|s: &mut State| set_watermark_scope(s, WatermarkScope::All)),
        )
        .child(
            choice_chip(
                design,
                "pdf-watermark-scope-selected",
                tr("Selected pages"),
                tools.watermark_scope == WatermarkScope::Selected,
                locked,
            )
            .on_press(|s: &mut State| set_watermark_scope(s, WatermarkScope::Selected)),
        );
    let mut pages_col = col().w_full().gap(6.0).child(scopes);
    if tools.watermark_scope == WatermarkScope::Selected {
        pages_col = pages_col.child(caption_text(
            design,
            tr("Use the checkboxes in the page list to choose pages."),
        ));
    }
    sections.push(options_section(design, tr("Pages"), pages_col));
    sections
}

fn images_options(s: &State, design: &Design) -> Vec<El> {
    let p = design.palette;
    let tools = &s.pdf_tools;
    let locked = tools.running.is_some();
    let mut sections = Vec::new();
    let mut fits = radio_group(design, "pdf-images-fit", tr("Page size"));
    for (fit, key, label) in [
        (ImagePageFit::ImageSize, "size", tr("Original size")),
        (ImagePageFit::A4, "a4", tr("A4")),
        (ImagePageFit::Letter, "letter", tr("Letter")),
    ] {
        fits = fits.child(
            choice_chip(
                design,
                format!("pdf-images-fit-{key}"),
                label,
                tools.images_fit == fit,
                locked,
            )
            .on_press(move |s: &mut State| {
                if s.pdf_tools.running.is_none() {
                    s.pdf_tools.images_fit = fit;
                }
            }),
        );
    }
    let mut setup = col().w_full().gap(10.0).child(fits);
    match tools.images_fit {
        ImagePageFit::ImageSize => {
            let mut dpi_row = radio_group(design, "pdf-images-dpi", tr("Resolution"));
            for dpi in [72.0_f32, 150.0, 300.0] {
                dpi_row = dpi_row.child(
                    choice_chip(
                        design,
                        format!("pdf-images-dpi-{}", dpi as u32),
                        format!("{} DPI", dpi as u32),
                        (tools.images_dpi - dpi).abs() < 0.1,
                        locked,
                    )
                    .on_press(move |s: &mut State| {
                        if s.pdf_tools.running.is_none() {
                            s.pdf_tools.images_dpi = dpi;
                        }
                    }),
                );
            }
            setup = setup
                .child(text(tr("Resolution")).font(design.caption()).color(p.supporting))
                .child(dpi_row)
                .child(caption_text(
                    design,
                    tr("Page size follows the image at this resolution. Higher DPI means smaller pages."),
                ));
        }
        ImagePageFit::A4 | ImagePageFit::Letter => {
            let mut margin_row = radio_group(design, "pdf-images-margin", tr("Page margin"));
            for (margin, key, label) in [
                (0.0_f32, "0", tr("None")),
                (24.0_f32, "24", tr("Narrow · 24 pt")),
                (48.0_f32, "48", tr("Wide · 48 pt")),
            ] {
                margin_row = margin_row.child(
                    choice_chip(
                        design,
                        format!("pdf-images-margin-{key}"),
                        label,
                        (tools.images_margin_pt - margin).abs() < 0.1,
                        locked,
                    )
                    .on_press(move |s: &mut State| {
                        if s.pdf_tools.running.is_none() {
                            s.pdf_tools.images_margin_pt = margin;
                        }
                    }),
                );
            }
            setup = setup
                .child(
                    text(tr("Margin"))
                        .font(design.caption())
                        .color(p.supporting),
                )
                .child(margin_row)
                .child(caption_text(
                    design,
                    tr("Landscape images turn their page to landscape when fitted to paper."),
                ));
        }
    }
    sections.push(options_section(design, tr("Page setup"), setup));
    let mut list = col().key("pdf-images-list").w_full().gap(4.0);
    if tools.images.is_empty() {
        list = list.child(
            col()
                .key("pdf-images-empty")
                .w_full()
                .gap(6.0)
                .padding(14.0)
                .radius(3.0)
                .fill(p.quiet)
                .border(1.0, p.rule)
                .child(icon("image", p.muted, 20.0))
                .child(
                    text(tr("No images yet. Add PNG, JPEG, WebP or GIF files."))
                        .font(design.caption())
                        .color(p.supporting)
                        .wrap(),
                ),
        );
    }
    for (index, entry) in tools.images.iter().enumerate() {
        let previewing = tools.images_preview_index == index;
        let mut row_el = row()
            .key(format!("pdf-images-row-{index}"))
            .w_full()
            .min_h(46.0)
            .px(8.0)
            .py(4.0)
            .gap(8.0)
            .center_y()
            .radius(3.0)
            .fill(if previewing { p.selected } else { p.quiet })
            .border(1.0, if previewing { p.lead } else { p.rule })
            .on_press(move |s: &mut State| select_image_preview(s, index));
        let thumb: El = match &entry.state {
            ImageEntryState::Ready { preview, .. } => {
                let scale = (36.0 / preview.width.max(1) as f32)
                    .min(28.0 / preview.height.max(1) as f32)
                    .max(0.05);
                row()
                    .w(44.0)
                    .h(34.0)
                    .center()
                    .fill(Color::WHITE)
                    .border(1.0, p.rule)
                    .radius(2.0)
                    .child(
                        el().size(
                            (preview.width as f32 * scale).max(1.0),
                            (preview.height as f32 * scale).max(1.0),
                        )
                        .pixels(&preview.pixels),
                    )
            }
            ImageEntryState::Pending => row()
                .w(44.0)
                .h(34.0)
                .center()
                .fill(p.inset)
                .border(1.0, p.rule)
                .radius(2.0)
                .child(icon("image", p.muted, 14.0)),
            ImageEntryState::Failed(_) => row()
                .w(44.0)
                .h(34.0)
                .center()
                .fill(p.inset)
                .border(1.0, p.rule)
                .radius(2.0)
                .child(icon("close", p.error, 14.0)),
        };
        let (caption_text, caption_color) = match &entry.state {
            ImageEntryState::Pending => (tr("Reading…").to_owned(), p.muted),
            ImageEntryState::Failed(error) => (error.clone(), p.error),
            ImageEntryState::Ready {
                display_width,
                display_height,
                ..
            } => (
                format!("{} × {} px", display_width, display_height),
                p.muted,
            ),
        };
        row_el = row_el
            .child(thumb)
            .child(
                col()
                    .grow(1.0)
                    .min_w(0.0)
                    .gap(1.0)
                    .child(
                        text(entry.label())
                            .font(design.body())
                            .color(p.ink)
                            .truncate(),
                    )
                    .child(
                        text(caption_text)
                            .font(design.caption())
                            .color(caption_color)
                            .truncate(),
                    ),
            )
            .child(
                mini_icon_button(
                    design,
                    format!("pdf-images-up-{index}"),
                    format!("Move image {} up", index + 1),
                    "arrow-up",
                    locked || index == 0,
                )
                .on_press(move |s: &mut State| move_image(s, index, -1)),
            )
            .child(
                mini_icon_button(
                    design,
                    format!("pdf-images-down-{index}"),
                    format!("Move image {} down", index + 1),
                    "arrow-down",
                    locked || index + 1 >= tools.images.len(),
                )
                .on_press(move |s: &mut State| move_image(s, index, 1)),
            )
            .child(
                mini_icon_button(
                    design,
                    format!("pdf-images-remove-{index}"),
                    format!("Remove image {}", index + 1),
                    "close",
                    locked,
                )
                .on_press(move |s: &mut State| remove_image(s, index)),
            );
        list = list.child(row_el);
    }
    let mut list_col = col()
        .w_full()
        .gap(8.0)
        .child(caption_text(
            design,
            tr("Each image becomes one page, from top to bottom. Click a row to preview it."),
        ))
        .child(list);
    if !tools.images.is_empty() {
        list_col = list_col.child(
            row().w_full().justify_end().child(
                quiet_button(
                    design,
                    "pdf-images-add",
                    tr("Add images"),
                    tr("Add images…"),
                )
                .disabled(locked)
                .on_press(|s: &mut State, tx: &mut Tx| {
                    if s.pdf_tools.running.is_none() {
                        request_image_files_picker(tx);
                    }
                }),
            ),
        );
    }
    sections.push(options_section(design, tr("Images in order"), list_col));
    sections
}

fn password_options(s: &State, design: &Design) -> Vec<El> {
    let tools = &s.pdf_tools;
    let locked = tools.running.is_some();
    let mut fields = col().w_full().gap(10.0);
    fields = fields
        .child(
            col()
                .w_full()
                .gap(5.0)
                .child(
                    text(tr("Password"))
                        .font(design.caption())
                        .color(design.palette.supporting),
                )
                .child(
                    text_field_el(
                        design,
                        &tools.password,
                        "pdf-password-input",
                        tr("Password"),
                        tr("Enter a password"),
                        locked,
                    )
                    .secure()
                    .on_edit(|s: &mut State| &mut s.pdf_tools.password),
                ),
        )
        .child(
            col()
                .w_full()
                .gap(5.0)
                .child(
                    text(tr("Confirm password"))
                        .font(design.caption())
                        .color(design.palette.supporting),
                )
                .child(
                    text_field_el(
                        design,
                        &tools.password_confirm,
                        "pdf-password-confirm",
                        tr("Confirm password"),
                        tr("Repeat the password"),
                        locked,
                    )
                    .secure()
                    .on_edit(|s: &mut State| &mut s.pdf_tools.password_confirm),
                ),
        )
        .child(caption_text(
            design,
            tr("Up to 127 bytes. The password is used only for this export, is never logged or stored, and is cleared after a successful export."),
        ));
    let mut encryption = col()
        .key("pdf-password-encryption")
        .role("radiogroup")
        .label(tr("Encryption strength"))
        .focus_group()
        .focus_follows()
        .w_full()
        .gap(6.0);
    encryption = encryption
        .child(
            radio_card(
                design,
                "pdf-password-aes256",
                tr("AES-256"),
                tr("Recommended. PDF 2.0 encryption for current PDF readers."),
                tools.password_encryption == PdfEncryption::Aes256,
                locked,
            )
            .on_press(|s: &mut State| {
                if s.pdf_tools.running.is_none() {
                    s.pdf_tools.password_encryption = PdfEncryption::Aes256;
                }
            }),
        )
        .child(
            radio_card(
                design,
                "pdf-password-aes128",
                tr("AES-128"),
                tr("Compatibility choice for older readers. PDF 1.7 encryption."),
                tools.password_encryption == PdfEncryption::Aes128,
                locked,
            )
            .on_press(|s: &mut State| {
                if s.pdf_tools.running.is_none() {
                    s.pdf_tools.password_encryption = PdfEncryption::Aes128;
                }
            }),
        );
    vec![
        options_section(design, tr("Password"), fields),
        options_section(design, tr("Encryption"), encryption),
        note_block(
            design,
            "pdf-password-note",
            "lock",
            tr(
                "The new copy asks for this password to open. Printing and editing stay allowed; PDF Tools does not add restriction flags, never stores the password and cannot recover it if forgotten.",
            ),
        ),
    ]
}

fn tool_options(s: &State, design: &Design) -> El {
    let p = design.palette;
    let sections = match s.pdf_tools.tool {
        PdfToolKind::Pages => pages_options(s, design),
        PdfToolKind::Split => split_options(s, design),
        PdfToolKind::Merge => merge_options(s, design),
        PdfToolKind::Compress => compress_options(s, design),
        PdfToolKind::Watermark => watermark_options(s, design),
        PdfToolKind::Signature => signature_options(s, design),
        PdfToolKind::Images => images_options(s, design),
        PdfToolKind::Password => password_options(s, design),
    };
    let content = col()
        .key("pdf-options")
        .w_full()
        .gap(18.0)
        .children(sections);
    let _ = p;
    content
}

fn plan_lines_rows(design: &Design, plan: &ExportPlan) -> El {
    let p = design.palette;
    let mut rows = col().w_full().gap(4.0);
    if plan.lines.is_empty() {
        rows = rows.child(
            text(tr("No plan yet"))
                .font(design.caption())
                .color(p.muted),
        );
    }
    for (index, (label, value)) in plan.lines.iter().enumerate() {
        rows = rows.child(
            row()
                .w_full()
                .gap(8.0)
                .items_start()
                .child(
                    text(label.clone())
                        .font(design.caption())
                        .color(p.muted)
                        .w(76.0),
                )
                .child(
                    text(value.clone())
                        .key(format!("pdf-summary-line-{index}"))
                        .font(design.caption())
                        .color(p.supporting)
                        .grow(1.0)
                        .min_w(0.0)
                        .wrap(),
                ),
        );
    }
    rows
}

fn plan_summary_block(design: &Design, plan: &ExportPlan) -> El {
    col()
        .key("pdf-summary")
        .w_full()
        .gap(6.0)
        .child(section_heading(design, tr("Plan").to_owned()))
        .child(plan_lines_rows(design, plan))
}

fn warnings_block(design: &Design, plan: &ExportPlan) -> El {
    if plan.warnings.is_empty() {
        return el();
    }
    let p = design.palette;
    let mut block = col()
        .key("pdf-warnings")
        .w_full()
        .gap(5.0)
        .child(section_heading(design, tr("Good to know").to_owned()));
    for (index, warning) in plan.warnings.iter().enumerate() {
        block = block.child(
            row()
                .w_full()
                .gap(6.0)
                .items_start()
                .child(el().pt(6.0).w(4.0).h(4.0).radius(2.0).fill(p.muted))
                .child(
                    text(warning.clone())
                        .key(format!("pdf-warning-{index}"))
                        .font(design.caption())
                        .color(p.supporting)
                        .grow(1.0)
                        .min_w(0.0)
                        .wrap(),
                ),
        );
    }
    block
}

fn destination_block(s: &PdfToolsState, design: &Design, plan: &ExportPlan) -> El {
    let p = design.palette;
    let locked = s.running.is_some();
    let resolved_dir = s.output_dir.clone().or_else(|| default_output_dir(s));
    let folder_text = resolved_dir
        .map(|dir| dir.display().to_string())
        .unwrap_or_else(|| tr("No folder chosen").to_owned());
    col()
        .w_full()
        .gap(7.0)
        .child(section_heading(design, tr("Save to").to_owned()))
        .child(
            row()
                .w_full()
                .gap(6.0)
                .center_y()
                .child(
                    text(folder_text)
                        .key("pdf-output-folder")
                        .font(design.caption())
                        .color(p.supporting)
                        .grow(1.0)
                        .min_w(0.0)
                        .truncate(),
                )
                .child(
                    quiet_button(
                        design,
                        "pdf-output-folder-button",
                        tr("Choose output folder"),
                        tr("Change…"),
                    )
                    .disabled(locked)
                    .h(28.0)
                    .px(8.0)
                    .on_press(|s: &mut State, tx: &mut Tx| {
                        if s.pdf_tools.running.is_none() {
                            request_output_folder_picker(tx);
                        }
                    }),
                ),
        )
        .child(
            col()
                .w_full()
                .gap(4.0)
                .child(
                    text(if s.tool == PdfToolKind::Split {
                        tr("Base file name")
                    } else {
                        tr("File name")
                    })
                    .font(design.caption())
                    .color(p.muted),
                )
                .child(
                    text_field_el(
                        design,
                        &s.output_name,
                        "pdf-output-name",
                        tr("Output file name"),
                        "document.pdf",
                        locked,
                    )
                    .on_edit(|s: &mut State| &mut s.pdf_tools.output_name),
                )
                .child(if s.tool == PdfToolKind::Split {
                    text(tr("Parts add their page numbers automatically."))
                        .font(design.caption())
                        .color(p.muted)
                        .wrap()
                } else {
                    el()
                }),
        )
        .child(
            text(format!("{} {}", tr("Writes"), plan.destination_preview))
                .key("pdf-output-destination")
                .font(design.caption())
                .color(p.muted)
                .wrap(),
        )
}

fn plan_feedback(s: &PdfToolsState, design: &Design, plan: &ExportPlan, fingerprint: &str) -> El {
    let p = design.palette;
    let mut block = col().w_full().gap(6.0);
    if plan.pending && plan.errors.is_empty() {
        block = block.child(
            text(tr("Reading the document…"))
                .key("pdf-pending")
                .role("status")
                .font(design.caption())
                .color(p.supporting)
                .wrap(),
        );
    }
    let password_cleared_after_export = visible_result(s, fingerprint).is_some()
        && s.tool == PdfToolKind::Password
        && s.password.text.is_empty()
        && s.password_confirm.text.is_empty()
        && !plan.errors.is_empty();
    if !plan.errors.is_empty() && !password_cleared_after_export {
        block = block.child(
            row()
                .w_full()
                .gap(6.0)
                .items_start()
                .child(el().pt(2.0).child(icon("close", p.error, 13.0)))
                .child(
                    text(plan.errors.join(" "))
                        .key("pdf-error")
                        .role("alert")
                        .font(design.caption())
                        .color(p.error)
                        .wrap()
                        .grow(1.0)
                        .min_w(0.0),
                ),
        );
    } else if password_cleared_after_export {
        block = block.child(
            text(tr(
                "Password cleared after export. Enter it again to protect another copy.",
            ))
            .key("pdf-password-cleared-hint")
            .font(design.caption())
            .color(p.supporting)
            .wrap(),
        );
    }
    if let Some(notice) = visible_notice(s, fingerprint) {
        block = block.child(
            text(notice.to_owned())
                .key("pdf-notice")
                .font(design.caption())
                .color(p.supporting)
                .wrap(),
        );
    }
    block
}

fn export_action(s: &PdfToolsState, design: &Design, plan: &ExportPlan) -> El {
    let p = design.palette;
    if let Some(running) = s.running.as_ref() {
        let cancelled = running.cancellation.is_cancelled();
        return col()
            .key("pdf-running")
            .role("status")
            .w_full()
            .gap(8.0)
            .child(
                row()
                    .w_full()
                    .gap(8.0)
                    .center_y()
                    .child(icon("export", p.supporting, 15.0))
                    .child(
                        text(if cancelled {
                            tr("Cancelling…")
                        } else {
                            tr("Exporting…")
                        })
                        .key("pdf-running-label")
                        .font(design.label())
                        .color(p.ink)
                        .grow(1.0)
                        .min_w(0.0)
                        .truncate(),
                    )
                    .child(
                        quiet_button(
                            design,
                            "pdf-cancel",
                            tr("Cancel export"),
                            if cancelled {
                                tr("Cancelling…")
                            } else {
                                tr("Cancel")
                            },
                        )
                        .disabled(cancelled)
                        .h(28.0)
                        .px(8.0)
                        .on_press(|s: &mut State| cancel_running_export(s)),
                    ),
            )
            .child(
                text(format!(
                    "{} · {}",
                    running.label,
                    tr("source files stay unchanged")
                ))
                .font(design.caption())
                .color(p.supporting)
                .wrap(),
            )
            .child(caption_text(
                design,
                tr("The new copy is written only after it is complete."),
            ));
    }
    let enabled = !plan.pending && plan.errors.is_empty();
    let label = plan.export_label.clone();
    if enabled {
        row()
            .key("pdf-export")
            .role("button")
            .label(label.clone())
            .focusable(true)
            .press_on_return()
            .focus_ring(2.0, 2.0, p.focus)
            .h(34.0)
            .w_full()
            .center()
            .gap(7.0)
            .radius(3.0)
            .fill(p.action)
            .hover(p.action.alpha(0.88))
            .on_press(|s: &mut State| export_clicked(s))
            .child(icon("export", p.on_action, 15.0))
            .child(
                text(label)
                    .font(design.label())
                    .color(p.on_action)
                    .truncate(),
            )
    } else {
        row()
            .key("pdf-export")
            .role("button")
            .label(label.clone())
            .disabled(true)
            .focusable(false)
            .h(34.0)
            .w_full()
            .center()
            .gap(7.0)
            .radius(3.0)
            .fill(p.inset)
            .border(1.0, p.rule)
            .child(icon("export", p.muted, 15.0))
            .child(text(label).font(design.label()).color(p.muted).truncate())
    }
}

fn result_panel(s: &PdfToolsState, design: &Design, fingerprint: &str) -> El {
    let Some(result) = visible_result(s, fingerprint) else {
        return el();
    };
    let p = design.palette;
    let (icon_name, accent) = match result.kind {
        ResultKind::Success => ("check", p.success),
        ResultKind::Notice => ("compress", p.lead),
        ResultKind::Error => ("close", p.error),
    };
    let mut panel = col()
        .key("pdf-result")
        .role(if result.kind == ResultKind::Error {
            "alert"
        } else {
            "status"
        })
        .w_full()
        .gap(8.0)
        .padding(12.0)
        .radius(3.0)
        .fill(p.quiet)
        .border(
            1.0,
            if result.kind == ResultKind::Error {
                p.error
            } else {
                p.rule
            },
        )
        .child(
            row()
                .w_full()
                .gap(8.0)
                .items_start()
                .child(el().pt(1.0).child(icon(icon_name, accent, 16.0)))
                .child(
                    col()
                        .grow(1.0)
                        .min_w(0.0)
                        .gap(2.0)
                        .child(
                            text(result.headline.clone())
                                .key("pdf-result-title")
                                .font(design.label())
                                .color(if result.kind == ResultKind::Error {
                                    p.error
                                } else {
                                    p.ink
                                })
                                .wrap(),
                        )
                        .child(
                            text(result.detail.clone())
                                .key("pdf-result-detail")
                                .font(design.caption())
                                .color(p.supporting)
                                .wrap(),
                        ),
                ),
        );
    for (index, file) in result.outputs.iter().enumerate() {
        panel = panel.child(
            row()
                .w_full()
                .gap(8.0)
                .center_y()
                .child(
                    col()
                        .grow(1.0)
                        .min_w(0.0)
                        .gap(1.0)
                        .child(
                            text(file_name_of(&file.path))
                                .key(format!("pdf-result-file-{index}"))
                                .font(design.body())
                                .color(p.ink)
                                .truncate(),
                        )
                        .child(
                            text(format!(
                                "{} · {}",
                                file.label,
                                format_file_size(file.size_bytes)
                            ))
                            .font(design.caption())
                            .color(p.muted)
                            .truncate(),
                        ),
                )
                .child(
                    quiet_button(
                        design,
                        format!("pdf-reveal-{index}"),
                        format!("Show {} in folder", file_name_of(&file.path)),
                        tr("Show"),
                    )
                    .h(28.0)
                    .px(8.0)
                    .on_press(move |s: &mut State, tx: &mut Tx| {
                        reveal_result_file(s, tx, index);
                    }),
                ),
        );
    }
    panel.child(
        row().w_full().justify_end().child(
            quiet_button(
                design,
                "pdf-result-dismiss",
                tr("Dismiss result"),
                tr("Dismiss"),
            )
            .h(28.0)
            .px(8.0)
            .on_press(|s: &mut State| dismiss_result(s)),
        ),
    )
}

fn export_content(
    s: &PdfToolsState,
    design: &Design,
    plan: &ExportPlan,
    fingerprint: &str,
    include_result: bool,
) -> El {
    let p = design.palette;
    let mut body = col()
        .w_full()
        .gap(14.0)
        .child(
            col()
                .key("pdf-export-intro")
                .w_full()
                .gap(3.0)
                .child(section_heading(design, tr("Export").to_owned()))
                .child(
                    text(tr("Writes new copies only. Existing files ask before replacing; source files are never overwritten."))
                        .font(design.caption())
                        .color(p.supporting)
                        .wrap(),
                ),
        )
        .child(plan_summary_block(design, plan))
        .child(
            col()
                .key("pdf-export-warnings-slot")
                .w_full()
                .child(warnings_block(design, plan)),
        )
        .child(
            col()
                .key("pdf-export-destination-slot")
                .w_full()
                .child(destination_block(s, design, plan)),
        )
        .child(
            col()
                .key("pdf-export-feedback-slot")
                .w_full()
                .child(plan_feedback(s, design, plan, fingerprint)),
        )
        .child(export_action(s, design, plan));
    if include_result {
        body = body.child(
            col()
                .key("pdf-export-result-slot")
                .w_full()
                .child(result_panel(s, design, fingerprint)),
        );
    }
    body
}

fn export_margin(s: &State, design: &Design, plan: &ExportPlan, width: f32) -> El {
    let p = design.palette;
    let fingerprint = plan.fingerprint.clone();
    col()
        .key("pdf-export-panel")
        .w(width)
        .h_full()
        .min_h(0.0)
        .fill(p.quiet)
        .border_sides([1.0, 0.0, 0.0, 0.0], p.rule)
        .child(
            col()
                .key("pdf-export-scroll")
                .w_full()
                .h_full()
                .min_h(0.0)
                .scroll(ScrollSpec {
                    stick_bottom: false,
                })
                .padding(16.0)
                .child(export_content(
                    &s.pdf_tools,
                    design,
                    plan,
                    &fingerprint,
                    true,
                )),
        )
}

fn options_block(s: &State, design: &Design) -> El {
    let p = design.palette;
    col()
        .key("pdf-options-panel")
        .w_full()
        .fill(p.quiet)
        .border_sides([0.0, 1.0, 0.0, 0.0], p.rule)
        .padding(16.0)
        .child(tool_options(s, design))
}

fn main_column(
    s: &State,
    design: &Design,
    available_w: f32,
    max_h: f32,
    show_result: bool,
    include_options: bool,
) -> El {
    let fingerprint = plan_export(&s.pdf_tools, false).fingerprint;
    let result_slot = if show_result {
        col()
            .w_full()
            .px(16.0)
            .pt(10.0)
            .child(result_panel(&s.pdf_tools, design, &fingerprint))
    } else {
        el()
    };
    let options_slot = if include_options {
        options_block(s, design)
    } else {
        el()
    };
    col()
        .key("pdf-tools-main")
        .w_full()
        .grow(1.0)
        .min_w(0.0)
        .h_full()
        .min_h(0.0)
        .scroll(ScrollSpec {
            stick_bottom: false,
        })
        .child(
            col()
                .key("pdf-main-banner")
                .w_full()
                .padding(16.0)
                .pb(2.0)
                .child(tool_banner(&s.pdf_tools, design)),
        )
        .child(
            col()
                .key("pdf-main-result-slot")
                .w_full()
                .child(result_slot),
        )
        .child(
            col()
                .key("pdf-main-preview-slot")
                .w_full()
                .child(preview_panel(s, design, available_w, max_h)),
        )
        .child(
            col()
                .key("pdf-main-options-slot")
                .w_full()
                .child(options_slot),
        )
}

fn register_ledger(s: &State, design: &Design, plan: &ExportPlan) -> El {
    let p = design.palette;
    let fingerprint = plan.fingerprint.clone();
    let plan_col = col()
        .key("pdf-summary")
        .grow(1.0)
        .min_w(0.0)
        .gap(6.0)
        .pr(18.0)
        .child(section_heading(design, tr("Plan").to_owned()))
        .child(plan_lines_rows(design, plan))
        .child(warnings_block(design, plan));
    let destination_col = col()
        .w(316.0)
        .gap(6.0)
        .px(18.0)
        .border_sides([1.0, 0.0, 1.0, 0.0], p.rule)
        .child(destination_block(&s.pdf_tools, design, plan));
    let action_col = col()
        .w(292.0)
        .gap(8.0)
        .pl(18.0)
        .child(section_heading(design, tr("Export").to_owned()))
        .child(plan_feedback(&s.pdf_tools, design, plan, &fingerprint))
        .child(export_action(&s.pdf_tools, design, plan));
    col()
        .key("pdf-export-ledger")
        .w_full()
        .min_h(236.0)
        .fill(p.quiet)
        .border_sides([0.0, 1.0, 0.0, 0.0], p.strong_rule)
        .px(18.0)
        .py(14.0)
        .child(
            row()
                .w_full()
                .grow(1.0)
                .items_stretch()
                .child(plan_col)
                .child(destination_col)
                .child(action_col),
        )
}

fn marginalia_layout(
    s: &State,
    design: &Design,
    viewport_w: f32,
    viewport_h: f32,
    plan: &ExportPlan,
) -> El {
    let p = design.palette;
    let index_w = 200.0;
    let export_w = 288.0;
    let rail_w = 170.0;
    let show_rail = s.pdf_tools.tool.needs_source() && s.pdf_tools.source_ready().is_some();
    let center_w = viewport_w - index_w - export_w;
    let main_w = center_w - if show_rail { rail_w } else { 0.0 };
    let max_h = (viewport_h - 330.0).clamp(220.0, 430.0);
    row()
        .key("pdf-tools-layout")
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .fill(p.ground)
        .child(vertical_tool_index(&s.pdf_tools, design, index_w))
        .child(
            col()
                .key("pdf-workbench")
                .grow(1.0)
                .min_w(0.0)
                .h_full()
                .min_h(0.0)
                .child(source_bar(&s.pdf_tools, design))
                .child(picker_panel(&s.pdf_tools, design))
                .child(
                    row()
                        .grow(1.0)
                        .min_h(0.0)
                        .child(if show_rail {
                            page_rail(s, design, rail_w, false)
                        } else {
                            el()
                        })
                        .child(main_column(s, design, main_w, max_h, false, true)),
                ),
        )
        .child(export_margin(s, design, plan, export_w))
}

fn register_layout(
    s: &State,
    design: &Design,
    viewport_w: f32,
    viewport_h: f32,
    plan: &ExportPlan,
) -> El {
    let p = design.palette;
    let index_w = 168.0;
    let rail_w = 170.0;
    let options_w = 304.0;
    let show_rail = s.pdf_tools.tool.needs_source() && s.pdf_tools.source_ready().is_some();
    let center_w = viewport_w - index_w;
    let main_w = center_w - options_w - if show_rail { rail_w } else { 0.0 };
    let max_h = (viewport_h - 430.0).clamp(200.0, 340.0);
    col()
        .key("pdf-tools-layout")
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .fill(p.ground)
        .child(
            row()
                .w_full()
                .grow(1.0)
                .min_h(0.0)
                .child(vertical_tool_index(&s.pdf_tools, design, index_w))
                .child(
                    col()
                        .key("pdf-workbench")
                        .grow(1.0)
                        .min_w(0.0)
                        .h_full()
                        .min_h(0.0)
                        .child(source_bar(&s.pdf_tools, design))
                        .child(picker_panel(&s.pdf_tools, design))
                        .child(
                            row()
                                .grow(1.0)
                                .min_h(0.0)
                                .child(if show_rail {
                                    page_rail(s, design, rail_w, false)
                                } else {
                                    el()
                                })
                                .child(main_column(s, design, main_w, max_h, true, false))
                                .child(
                                    col()
                                        .key("pdf-options-column")
                                        .w(options_w)
                                        .h_full()
                                        .min_h(0.0)
                                        .fill(p.quiet)
                                        .border_sides([1.0, 0.0, 0.0, 0.0], p.rule)
                                        .child(
                                            col()
                                                .w_full()
                                                .h_full()
                                                .min_h(0.0)
                                                .scroll(ScrollSpec {
                                                    stick_bottom: false,
                                                })
                                                .padding(16.0)
                                                .child(tool_options(s, design)),
                                        ),
                                ),
                        ),
                ),
        )
        .child(register_ledger(s, design, plan))
}

fn fieldwork_layout(
    s: &State,
    design: &Design,
    viewport_w: f32,
    viewport_h: f32,
    plan: &ExportPlan,
) -> El {
    let p = design.palette;
    let export_w = 308.0;
    let rail_w = 170.0;
    let show_rail = s.pdf_tools.tool.needs_source() && s.pdf_tools.source_ready().is_some();
    let main_w = viewport_w - export_w - if show_rail { rail_w } else { 0.0 };
    let max_h = (viewport_h - 400.0).clamp(200.0, 380.0);
    col()
        .key("pdf-tools-layout")
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .fill(p.ground)
        .child(fieldwork_band(&s.pdf_tools, design))
        .child(horizontal_tool_strip(&s.pdf_tools, design))
        .child(
            row()
                .grow(1.0)
                .min_h(0.0)
                .child(
                    col()
                        .key("pdf-workbench")
                        .grow(1.0)
                        .min_w(0.0)
                        .h_full()
                        .min_h(0.0)
                        .child(source_bar(&s.pdf_tools, design))
                        .child(picker_panel(&s.pdf_tools, design))
                        .child(
                            row()
                                .grow(1.0)
                                .min_h(0.0)
                                .child(if show_rail {
                                    page_rail(s, design, rail_w, false)
                                } else {
                                    el()
                                })
                                .child(main_column(s, design, main_w, max_h, false, true)),
                        ),
                )
                .child(export_margin(s, design, plan, export_w)),
        )
}

fn narrow_layout(s: &State, design: &Design, viewport_w: f32, plan: &ExportPlan) -> El {
    let p = design.palette;
    let fingerprint = plan.fingerprint.clone();
    let show_rail = s.pdf_tools.tool.needs_source() && s.pdf_tools.source_ready().is_some();
    let rail_slot = if show_rail {
        col()
            .key("pdf-narrow-rail-slot")
            .w_full()
            .child(page_rail(s, design, viewport_w, true))
    } else {
        col().key("pdf-narrow-rail-slot")
    };
    let result_slot = if visible_result(&s.pdf_tools, &fingerprint).is_some() {
        col()
            .key("pdf-narrow-result-slot")
            .w_full()
            .px(16.0)
            .pt(12.0)
            .child(result_panel(&s.pdf_tools, design, &fingerprint))
    } else {
        col().key("pdf-narrow-result-slot")
    };
    col()
        .key("pdf-tools-layout")
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .scroll(ScrollSpec {
            stick_bottom: false,
        })
        .child(narrow_header(design))
        .child(horizontal_tool_strip(&s.pdf_tools, design))
        .child(source_bar(&s.pdf_tools, design))
        .child(picker_panel(&s.pdf_tools, design))
        .child(
            col()
                .key("pdf-narrow-banner")
                .w_full()
                .padding(16.0)
                .pb(2.0)
                .child(tool_banner(&s.pdf_tools, design)),
        )
        .child(rail_slot)
        .child(result_slot)
        .child(preview_panel(s, design, viewport_w, 340.0))
        .child(options_block(s, design))
        .child(
            col()
                .key("pdf-export-panel")
                .w_full()
                .fill(p.quiet)
                .border_sides([0.0, 1.0, 0.0, 0.0], p.strong_rule)
                .padding(16.0)
                .child(export_content(
                    &s.pdf_tools,
                    design,
                    plan,
                    &fingerprint,
                    false,
                )),
        )
}

fn overwrite_modal(s: &State, design: &Design) -> El {
    let Some(pending) = s.pdf_tools.overwrite_pending.as_ref() else {
        return el();
    };
    let p = design.palette;
    let mut dialog = col()
        .key("pdf-overwrite-dialog")
        .role("dialog")
        .label(tr("Replace existing files?"))
        .w(480.0)
        .max_w(560.0)
        .gap(12.0)
        .padding(20.0)
        .radius(6.0)
        .fill(p.quiet)
        .border(1.0, p.strong_rule)
        .shadow(12.0, 24.0, p.shadow)
        .modal(true, cancel_overwrite)
        .on_escape(|s: &mut State, _| cancel_overwrite(s))
        .focus_return("pdf-export")
        .child(
            text(tr("Replace existing files?"))
                .key("pdf-overwrite-title")
                .role("heading")
                .level(2)
                .font(design.selected_title())
                .color(p.ink),
        )
        .child(
            text(tr("These files already exist. Replacing them overwrites their contents. Your source PDFs are never overwritten."))
                .font(design.body())
                .color(p.supporting)
                .wrap(),
        );
    let mut files = col()
        .w_full()
        .gap(3.0)
        .padding(10.0)
        .radius(3.0)
        .fill(p.inset);
    for (index, path) in pending.existing.iter().enumerate() {
        files = files.child(
            text(path.display().to_string())
                .key(format!("pdf-overwrite-file-{index}"))
                .font(design.caption())
                .color(p.ink)
                .truncate(),
        );
    }
    dialog = dialog.child(files).child(
        row()
            .w_full()
            .gap(8.0)
            .justify_end()
            .child(
                quiet_button(
                    design,
                    "pdf-overwrite-cancel",
                    tr("Keep existing files"),
                    tr("Cancel"),
                )
                .autofocus()
                .on_press(|s: &mut State| cancel_overwrite(s)),
            )
            .child(
                action_button(
                    design,
                    "pdf-overwrite-confirm",
                    tr("Replace existing files and export"),
                    tr("Replace and export"),
                    true,
                )
                .on_press(|s: &mut State| confirm_overwrite(s)),
            ),
    );
    el().key("pdf-overwrite-backdrop")
        .pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
        .center()
        .fill(p.overlay)
        .child(dialog)
}

pub(crate) fn pdf_tools_view(s: &State, cx: &mut Cx<State>) -> El {
    let design = design_for(s, cx);
    let (viewport_w, viewport_h) = cx.window_size();
    let plan = plan_export(&s.pdf_tools, false);
    let inner = if viewport_w < 1080.0 {
        narrow_layout(s, &design, viewport_w, &plan)
    } else {
        match design.preset {
            LayoutPreset::Marginalia => {
                marginalia_layout(s, &design, viewport_w, viewport_h, &plan)
            }
            LayoutPreset::Register => register_layout(s, &design, viewport_w, viewport_h, &plan),
            LayoutPreset::Fieldwork => fieldwork_layout(s, &design, viewport_w, viewport_h, &plan),
        }
    };
    col()
        .key("pdf-tools")
        .w_full()
        .h_full()
        .fill(design.palette.ground)
        .child(inner)
        .child(overwrite_modal(s, &design))
}

#[cfg(test)]
mod tests;
