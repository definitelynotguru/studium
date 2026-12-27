//! Non-destructive PDF tool operations over new exported copies.
//!
//! Every operation reads a source PDF without modifying it and returns the
//! bytes (or, for split, the parts) of a new document. Encrypted and
//! digitally signed inputs are rejected so existing restrictions and
//! signatures are never stripped or invalidated. Rendering and visual
//! verification stay with PDFium in the parent module; this module owns only
//! document-structure edits with `lopdf`.

mod compress;
mod images;
mod stamps;

pub use compress::{CompressOptions, CompressionOutput, compress_pdf};
pub use images::{
    DecodedImage, ImagePageFit, ImageToPdfOptions, decode_signature_image, image_dimensions,
    image_page_layout, images_to_pdf,
};
pub use stamps::{
    NormalizedInk, STAMP_MARGIN_PT, SignaturePlacement, StampAnchor, StampRect, WatermarkSpec,
    add_watermark, normalize_ink_strokes, stamp_signature_image, stamp_signature_ink,
    validate_watermark,
};

use lopdf::encryption::crypt_filters::{Aes128CryptFilter, Aes256CryptFilter, CryptFilter};
use lopdf::{
    Dictionary, Document, EncryptionState, EncryptionVersion, Object, ObjectId, Permissions, Stream,
};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::fmt::{Display, Formatter};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PdfToolError {
    Io(String),
    Parse(String),
    Encrypted,
    Signed,
    NoPages,
    PageOutOfRange { page: u32, page_count: u32 },
    DuplicatePage { page: u32 },
    EmptyPageSelection,
    ReorderNotPermutation,
    InvalidRange(String),
    InvalidWatermark(String),
    InvalidSignature(String),
    InvalidImage(String),
    InvalidPassword(String),
    InvalidOption(String),
    EmptyInput,
    Cancelled,
    Encryption(String),
}

impl Display for PdfToolError {
    fn fmt(&self, f: &mut Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Io(error) => write!(f, "Could not read the file: {error}"),
            Self::Parse(error) => write!(f, "Could not read this PDF: {error}"),
            Self::Encrypted => write!(
                f,
                "This PDF is password protected. PDF Tools only edits unlocked PDFs and never removes existing protection."
            ),
            Self::Signed => write!(
                f,
                "This PDF has an existing digital signature or signature field. Editing it would invalidate that signature, so PDF Tools leaves it untouched."
            ),
            Self::NoPages => write!(f, "This PDF has no pages"),
            Self::PageOutOfRange { page, page_count } => write!(
                f,
                "Page {} is outside this {}-page PDF",
                page + 1,
                page_count
            ),
            Self::DuplicatePage { page } => {
                write!(f, "Page {} is selected more than once", page + 1)
            }
            Self::EmptyPageSelection => write!(f, "Select at least one page"),
            Self::ReorderNotPermutation => {
                write!(f, "The new page order must list every page exactly once")
            }
            Self::InvalidRange(message) => write!(f, "{message}"),
            Self::InvalidWatermark(message) => write!(f, "{message}"),
            Self::InvalidSignature(message) => write!(f, "{message}"),
            Self::InvalidImage(message) => write!(f, "{message}"),
            Self::InvalidPassword(message) => write!(f, "{message}"),
            Self::InvalidOption(message) => write!(f, "{message}"),
            Self::EmptyInput => write!(f, "Add at least one source file"),
            Self::Cancelled => write!(f, "The operation was cancelled"),
            Self::Encryption(message) => write!(f, "{message}"),
        }
    }
}

impl std::error::Error for PdfToolError {}

pub type ToolResult<T> = std::result::Result<T, PdfToolError>;

/// Cooperative cancellation shared between the UI and a background worker.
#[derive(Debug, Clone, Default)]
pub struct Cancellation {
    flag: Option<Arc<AtomicBool>>,
}

impl Cancellation {
    pub fn new() -> Self {
        Self {
            flag: Some(Arc::new(AtomicBool::new(false))),
        }
    }

    pub fn cancel(&self) {
        if let Some(flag) = &self.flag {
            flag.store(true, Ordering::Relaxed);
        }
    }

    pub fn is_cancelled(&self) -> bool {
        self.flag
            .as_ref()
            .is_some_and(|flag| flag.load(Ordering::Relaxed))
    }

    fn check(&self) -> ToolResult<()> {
        if self.is_cancelled() {
            Err(PdfToolError::Cancelled)
        } else {
            Ok(())
        }
    }
}

/// Visible size of one page. `width_pt` and `height_pt` are the unrotated
/// visible box dimensions; rotation is clockwise in degrees.
#[derive(Debug, Clone, PartialEq)]
pub struct PageInfo {
    pub width_pt: f32,
    pub height_pt: f32,
    pub rotation: u16,
}

impl PageInfo {
    pub fn display_size(&self) -> (f32, f32) {
        if matches!(self.rotation, 90 | 270) {
            (self.height_pt, self.width_pt)
        } else {
            (self.width_pt, self.height_pt)
        }
    }

    pub fn stamp_rect(&self, anchor: StampAnchor, width_fraction: f32, aspect: f32) -> StampRect {
        let (display_w, display_h) = self.display_size();
        let aspect = if aspect.is_finite() && aspect > 0.01 {
            aspect
        } else {
            1.0
        };
        let margin = STAMP_MARGIN_PT.min(display_w * 0.12).min(display_h * 0.12);
        let fraction = width_fraction.clamp(0.05, 0.95);
        let max_width = (display_w - 2.0 * margin).max(1.0);
        let max_height = (display_h - 2.0 * margin).max(1.0);
        let mut width = (display_w * fraction).min(max_width);
        let mut height = width / aspect;
        if height > max_height {
            height = max_height;
            width = height * aspect;
        }
        let x = match anchor {
            StampAnchor::TopLeft | StampAnchor::MiddleLeft | StampAnchor::BottomLeft => margin,
            StampAnchor::TopCenter | StampAnchor::Center | StampAnchor::BottomCenter => {
                (display_w - width) / 2.0
            }
            StampAnchor::TopRight | StampAnchor::MiddleRight | StampAnchor::BottomRight => {
                display_w - margin - width
            }
        };
        let y = match anchor {
            StampAnchor::TopLeft | StampAnchor::TopCenter | StampAnchor::TopRight => margin,
            StampAnchor::MiddleLeft | StampAnchor::Center | StampAnchor::MiddleRight => {
                (display_h - height) / 2.0
            }
            StampAnchor::BottomLeft | StampAnchor::BottomCenter | StampAnchor::BottomRight => {
                display_h - margin - height
            }
        };
        StampRect {
            x,
            y,
            width,
            height,
        }
    }
}

/// What an inspection found. Encrypted and signed documents are reported
/// rather than opened for edits.
#[derive(Debug, Clone, PartialEq)]
pub struct DocumentInspection {
    pub page_count: u32,
    pub encrypted: bool,
    pub signed: bool,
    pub has_forms: bool,
    pub has_xfa_form: bool,
    pub has_attachments: bool,
    pub pages: Vec<PageInfo>,
    pub file_bytes: u64,
}

impl DocumentInspection {
    pub fn blocking_error(&self) -> Option<PdfToolError> {
        if self.encrypted {
            Some(PdfToolError::Encrypted)
        } else if self.signed {
            Some(PdfToolError::Signed)
        } else if self.page_count == 0 {
            Some(PdfToolError::NoPages)
        } else {
            None
        }
    }

    pub fn page_info(&self, page: u32) -> Option<&PageInfo> {
        self.pages.get(page as usize)
    }
}

pub fn inspect_pdf(path: &Path) -> ToolResult<DocumentInspection> {
    let file_bytes = std::fs::metadata(path)
        .map_err(|error| PdfToolError::Io(error.to_string()))?
        .len();
    let document = Document::load(path).map_err(|error| {
        PdfToolError::Parse(format!("the file is not a readable PDF ({error})"))
    })?;
    let encrypted = document.is_encrypted() || document.was_encrypted();
    let signed = detect_signed(&document);
    let catalog = document.catalog().ok();
    let acro_form = catalog
        .and_then(|catalog| catalog.get(b"AcroForm").ok())
        .and_then(|object| resolve_dict(&document, object));
    let has_forms = acro_form.as_ref().is_some_and(|form| form.has(b"Fields"));
    let has_xfa_form = acro_form.as_ref().is_some_and(|form| form.has(b"XFA"));
    let has_attachments = catalog.is_some_and(|catalog| {
        let files = catalog
            .get(b"Names")
            .ok()
            .and_then(|object| resolve_dict(&document, object))
            .is_some_and(|names| names.has(b"EmbeddedFiles"));
        let af = catalog
            .get(b"AF")
            .ok()
            .map(|object| resolve_object(&document, object))
            .and_then(|object| object.as_array().map(|array| !array.is_empty()).ok())
            .unwrap_or(false);
        files || af
    });
    let page_map = document.get_pages();
    let page_count = page_map.len() as u32;
    let mut pages = Vec::with_capacity(page_map.len());
    if !encrypted {
        for page_id in page_map.values() {
            let (llx, lly, urx, ury) = page_box(&document, *page_id);
            pages.push(PageInfo {
                width_pt: (urx - llx).abs(),
                height_pt: (ury - lly).abs(),
                rotation: page_rotation(&document, *page_id),
            });
        }
    }
    Ok(DocumentInspection {
        page_count,
        encrypted,
        signed,
        has_forms,
        has_xfa_form,
        has_attachments,
        pages,
        file_bytes,
    })
}

fn object_dict(object: &Object) -> Option<&Dictionary> {
    match object {
        Object::Dictionary(dict) => Some(dict),
        Object::Stream(stream) => Some(&stream.dict),
        _ => None,
    }
}

fn resolved_array(document: &Document, object: &Object) -> Option<Vec<Object>> {
    match resolve_object(document, object) {
        Object::Array(array) => Some(array),
        _ => None,
    }
}

fn field_tree_has_signature(document: &Document, fields: &[Object], depth: u32) -> bool {
    if depth > 32 {
        return false;
    }
    for field in fields {
        let Some(dict) = resolve_dict(document, field) else {
            continue;
        };
        if dict
            .get(b"FT")
            .ok()
            .and_then(|ft| ft.as_name().ok())
            .is_some_and(|name| name == b"Sig")
        {
            return true;
        }
        if let Ok(kids) = dict.get(b"Kids") {
            if let Some(kids) = resolved_array(document, kids) {
                if field_tree_has_signature(document, &kids, depth + 1) {
                    return true;
                }
            }
        }
    }
    false
}

fn dict_has_signature_mark(dict: &Dictionary) -> bool {
    dict.get(b"Type")
        .ok()
        .and_then(|value| value.as_name().ok())
        .is_some_and(|name| name == b"Sig" || name == b"DocTimeStamp")
        || dict
            .get(b"FT")
            .ok()
            .and_then(|value| value.as_name().ok())
            .is_some_and(|name| name == b"Sig")
}

fn object_has_signature_mark(object: &Object, depth: u32) -> bool {
    if depth > 32 {
        return false;
    }
    match object {
        Object::Dictionary(dict) => {
            dict_has_signature_mark(dict)
                || dict
                    .iter()
                    .any(|(_, value)| object_has_signature_mark(value, depth + 1))
        }
        Object::Stream(stream) => {
            dict_has_signature_mark(&stream.dict)
                || stream
                    .dict
                    .iter()
                    .any(|(_, value)| object_has_signature_mark(value, depth + 1))
        }
        Object::Array(items) => items
            .iter()
            .any(|item| object_has_signature_mark(item, depth + 1)),
        _ => false,
    }
}

fn detect_signed(document: &Document) -> bool {
    if let Ok(catalog) = document.catalog() {
        if catalog
            .get(b"Perms")
            .ok()
            .and_then(|object| resolve_dict(document, object))
            .is_some_and(|perms| perms.has(b"DocMDP") || perms.has(b"UR3"))
        {
            return true;
        }
        if let Some(form) = catalog
            .get(b"AcroForm")
            .ok()
            .and_then(|object| resolve_dict(document, object))
        {
            if let Ok(fields) = form.get(b"Fields") {
                if let Some(fields) = resolved_array(document, fields) {
                    if field_tree_has_signature(document, &fields, 0) {
                        return true;
                    }
                }
            }
        }
    }
    for object in document.objects.values() {
        if object_has_signature_mark(object, 0) {
            return true;
        }
    }
    false
}

pub(crate) fn resolve_object(document: &Document, object: &Object) -> Object {
    let mut current = object.clone();
    for _ in 0..16 {
        if let Object::Reference(id) = current {
            match document.get_object(id) {
                Ok(next) => current = next.clone(),
                Err(_) => return Object::Null,
            }
        } else {
            return current;
        }
    }
    current
}

pub(crate) fn resolve_dict(document: &Document, object: &Object) -> Option<Dictionary> {
    match resolve_object(document, object) {
        Object::Dictionary(dict) => Some(dict),
        Object::Stream(stream) => Some(stream.dict),
        _ => None,
    }
}

fn number_of(object: &Object) -> Option<f32> {
    match object {
        Object::Integer(value) => Some(*value as f32),
        Object::Real(value) => Some(*value as f32),
        _ => None,
    }
}

fn rect_from_object(document: &Document, object: &Object) -> Option<[f32; 4]> {
    let resolved = resolve_object(document, object);
    let array = resolved.as_array().ok()?;
    if array.len() != 4 {
        return None;
    }
    let values = array
        .iter()
        .map(|value| number_of(&resolve_object(document, value)))
        .collect::<Option<Vec<f32>>>()?;
    Some([values[0], values[1], values[2], values[3]])
}

pub(crate) fn inherited_object(
    document: &Document,
    page_id: ObjectId,
    key: &[u8],
) -> Option<Object> {
    let mut current = page_id;
    let mut seen = HashSet::new();
    for _ in 0..64 {
        if !seen.insert(current) {
            break;
        }
        let dict = document.get_dictionary(current).ok()?;
        if let Ok(found) = dict.get(key) {
            return Some(found.clone());
        }
        let parent = dict
            .get(b"Parent")
            .ok()
            .and_then(|o| o.as_reference().ok())?;
        current = parent;
    }
    None
}

pub(crate) fn page_box(document: &Document, page_id: ObjectId) -> (f32, f32, f32, f32) {
    let crop = inherited_object(document, page_id, b"CropBox")
        .and_then(|object| rect_from_object(document, &object))
        .filter(|[llx, lly, urx, ury]| urx > llx && ury > lly);
    if let Some([llx, lly, urx, ury]) = crop {
        return (llx, lly, urx, ury);
    }
    let media = inherited_object(document, page_id, b"MediaBox")
        .and_then(|object| rect_from_object(document, &object))
        .filter(|[llx, lly, urx, ury]| urx > llx && ury > lly);
    if let Some([llx, lly, urx, ury]) = media {
        return (llx, lly, urx, ury);
    }
    (0.0, 0.0, 612.0, 792.0)
}

pub(crate) fn page_rotation(document: &Document, page_id: ObjectId) -> u16 {
    let degrees = inherited_object(document, page_id, b"Rotate")
        .map(|object| resolve_object(document, &object))
        .and_then(|object| object.as_i64().ok())
        .unwrap_or(0);
    let normalized = degrees.rem_euclid(360);
    if matches!(normalized, 90 | 180 | 270) {
        normalized as u16
    } else {
        0
    }
}

pub(crate) fn load_document(path: &Path) -> ToolResult<Document> {
    Document::load(path)
        .map_err(|error| PdfToolError::Parse(format!("failed to parse the PDF ({error})")))
}

pub(crate) fn load_for_edit(path: &Path) -> ToolResult<Document> {
    let document = load_document(path)?;
    if document.is_encrypted() || document.was_encrypted() {
        return Err(PdfToolError::Encrypted);
    }
    if detect_signed(&document) {
        return Err(PdfToolError::Signed);
    }
    Ok(document)
}

pub(crate) fn save_bytes(document: &mut Document) -> ToolResult<Vec<u8>> {
    let mut output = Vec::new();
    document
        .save_to(&mut output)
        .map_err(|error| PdfToolError::Parse(format!("failed to write the PDF ({error})")))?;
    Ok(output)
}

pub(crate) fn ensure_version_at_least(document: &mut Document, major: u32, minor: u32) {
    let current = document
        .version
        .split('.')
        .map(|part| part.parse::<u32>().unwrap_or(0))
        .collect::<Vec<_>>();
    let current_major = current.first().copied().unwrap_or(1);
    let current_minor = current.get(1).copied().unwrap_or(0);
    if (current_major, current_minor) < (major, minor) {
        document.version = format!("{major}.{minor}");
    }
}

fn validate_pages(pages: &[u32], page_count: u32) -> ToolResult<Vec<u32>> {
    if pages.is_empty() {
        return Err(PdfToolError::EmptyPageSelection);
    }
    let mut seen = HashSet::new();
    for &page in pages {
        if page >= page_count {
            return Err(PdfToolError::PageOutOfRange { page, page_count });
        }
        if !seen.insert(page) {
            return Err(PdfToolError::DuplicatePage { page });
        }
    }
    Ok(pages.to_vec())
}

fn page_ids(document: &Document) -> Vec<ObjectId> {
    document.get_pages().into_values().collect()
}

fn named_destination(document: &Document, name: &[u8]) -> Option<Object> {
    let catalog = document.catalog().ok()?;
    if let Some(dests) = catalog
        .get(b"Dests")
        .ok()
        .and_then(|object| resolve_dict(document, object))
    {
        if let Ok(dest) = dests.get(name) {
            return Some(dest.clone());
        }
    }
    let names = catalog
        .get(b"Names")
        .ok()
        .and_then(|object| resolve_dict(document, object))?;
    let tree = names
        .get(b"Dests")
        .ok()
        .and_then(|object| resolve_dict(document, object))?;
    name_tree_lookup(document, &tree, name, 0)
}

fn name_tree_lookup(
    document: &Document,
    node: &Dictionary,
    name: &[u8],
    depth: u32,
) -> Option<Object> {
    if depth > 32 {
        return None;
    }
    if let Ok(entries) = node.get(b"Names").and_then(Object::as_array) {
        let mut index = 0;
        while index + 1 < entries.len() {
            let key = resolve_object(document, &entries[index]);
            let bytes = match key {
                Object::String(bytes, _) => bytes,
                Object::Name(bytes) => bytes,
                _ => {
                    index += 2;
                    continue;
                }
            };
            if bytes == name {
                return Some(entries[index + 1].clone());
            }
            index += 2;
        }
    }
    if let Ok(kids) = node.get(b"Kids").and_then(Object::as_array) {
        for kid in kids {
            if let Some(kid_dict) = resolve_dict(document, kid) {
                if let Some(found) = name_tree_lookup(document, &kid_dict, name, depth + 1) {
                    return Some(found);
                }
            }
        }
    }
    None
}

fn destination_array(document: &Document, object: &Object) -> Option<(Vec<Object>, bool)> {
    let mut named = false;
    let mut current = object.clone();
    for _ in 0..8 {
        match resolve_object(document, &current) {
            Object::Array(array) => return Some((array, named)),
            Object::Dictionary(dict) => {
                current = dict.get(b"D").ok()?.clone();
            }
            Object::Name(name) => {
                named = true;
                current = named_destination(document, &name)?;
            }
            Object::String(name, _) => {
                named = true;
                current = named_destination(document, &name)?;
            }
            _ => return None,
        }
    }
    None
}

fn destination_page_id(document: &Document, array: &[Object]) -> Option<ObjectId> {
    let Object::Reference(id) = array.first()? else {
        return None;
    };
    let page_object = document.get_object(*id).ok()?;
    let dict = object_dict(page_object)?;
    if dict
        .get(b"Type")
        .ok()
        .and_then(|value| value.as_name().ok())
        .is_some_and(|name| name == b"Page")
    {
        Some(*id)
    } else {
        None
    }
}

enum LinkDecision {
    Keep,
    Drop,
    Rewrite(Vec<Object>),
}

fn classify_link(
    document: &Document,
    annotation: &Dictionary,
    kept: &HashSet<ObjectId>,
) -> LinkDecision {
    let dest_object = if let Ok(dest) = annotation.get(b"Dest") {
        Some((dest.clone(), false))
    } else if let Some(action) = annotation
        .get(b"A")
        .ok()
        .and_then(|object| resolve_dict(document, object))
    {
        let is_goto = action
            .get(b"S")
            .ok()
            .and_then(|value| value.as_name().ok())
            .is_some_and(|name| name == b"GoTo");
        if is_goto {
            action.get(b"D").ok().map(|dest| (dest.clone(), true))
        } else {
            return LinkDecision::Keep;
        }
    } else {
        None
    };
    let Some((dest_object, _from_action)) = dest_object else {
        return LinkDecision::Drop;
    };
    let Some((array, named)) = destination_array(document, &dest_object) else {
        return LinkDecision::Drop;
    };
    let Some(page_id) = destination_page_id(document, &array) else {
        return LinkDecision::Drop;
    };
    if !kept.contains(&page_id) {
        return LinkDecision::Drop;
    }
    if named {
        LinkDecision::Rewrite(array)
    } else {
        LinkDecision::Keep
    }
}

fn filter_links_on_pages(document: &mut Document, pages: &[ObjectId], kept: &HashSet<ObjectId>) {
    for &page_id in pages {
        let annotations = document
            .get_dictionary(page_id)
            .ok()
            .and_then(|page| page.get(b"Annots").ok().cloned());
        let Some(annotations) = annotations else {
            continue;
        };
        let Some(array) = resolve_object(document, &annotations)
            .as_array()
            .ok()
            .cloned()
        else {
            continue;
        };
        let mut kept_annotations = Vec::with_capacity(array.len());
        for entry in array {
            let Some(annotation) = resolve_dict(document, &entry) else {
                kept_annotations.push(entry);
                continue;
            };
            let is_link = annotation
                .get(b"Subtype")
                .ok()
                .and_then(|value| value.as_name().ok())
                .is_some_and(|name| name == b"Link");
            if !is_link {
                kept_annotations.push(entry);
                continue;
            }
            match classify_link(document, &annotation, kept) {
                LinkDecision::Keep => kept_annotations.push(entry),
                LinkDecision::Drop => {}
                LinkDecision::Rewrite(dest) => {
                    if let Object::Reference(id) = entry {
                        if let Ok(dict) = document.get_dictionary_mut(id) {
                            dict.set("Dest", Object::Array(dest));
                            dict.remove(b"A");
                        }
                        kept_annotations.push(entry);
                    } else {
                        let mut updated = annotation;
                        updated.set("Dest", Object::Array(dest));
                        updated.remove(b"A");
                        kept_annotations.push(Object::Dictionary(updated));
                    }
                }
            }
        }
        if let Ok(page) = document.get_dictionary_mut(page_id) {
            if kept_annotations.is_empty() {
                page.remove(b"Annots");
            } else {
                page.set("Annots", Object::Array(kept_annotations));
            }
        }
    }
}

fn materialize_inherited_page_attributes(document: &mut Document, page_id: ObjectId) {
    for key in [
        b"MediaBox".as_slice(),
        b"CropBox".as_slice(),
        b"Rotate".as_slice(),
        b"Resources".as_slice(),
        b"UserUnit".as_slice(),
    ] {
        let has_own = document
            .get_dictionary(page_id)
            .ok()
            .is_some_and(|page| page.has(key));
        if has_own {
            continue;
        }
        let Some(inherited) = inherited_object(document, page_id, key) else {
            continue;
        };
        if let Ok(page) = document.get_dictionary_mut(page_id) {
            page.set(key.to_vec(), inherited);
        }
    }
    let has_media = document
        .get_dictionary(page_id)
        .ok()
        .is_some_and(|page| page.has(b"MediaBox"));
    if !has_media {
        if let Ok(page) = document.get_dictionary_mut(page_id) {
            page.set(
                "MediaBox",
                Object::Array(vec![0.into(), 0.into(), 612.into(), 792.into()]),
            );
        }
    }
}

fn remove_names_dests(document: &mut Document) {
    let names = document
        .catalog()
        .ok()
        .and_then(|catalog| catalog.get(b"Names").ok().cloned());
    let Some(names) = names else {
        return;
    };
    match names {
        Object::Reference(id) => {
            let empty = if let Ok(dict) = document.get_dictionary_mut(id) {
                dict.remove(b"Dests");
                dict.is_empty()
            } else {
                false
            };
            if empty {
                if let Ok(catalog) = document.catalog_mut() {
                    catalog.remove(b"Names");
                }
            }
        }
        Object::Dictionary(mut dict) => {
            dict.remove(b"Dests");
            if let Ok(catalog) = document.catalog_mut() {
                if dict.is_empty() {
                    catalog.remove(b"Names");
                } else {
                    catalog.set("Names", Object::Dictionary(dict));
                }
            }
        }
        _ => {}
    }
}

fn remove_open_action(document: &mut Document) {
    if let Ok(catalog) = document.catalog_mut() {
        catalog.remove(b"OpenAction");
    }
}

fn retain_open_action(document: &mut Document, kept: &HashSet<ObjectId>) {
    let Some(action) = document
        .catalog()
        .ok()
        .and_then(|catalog| catalog.get(b"OpenAction").ok().cloned())
    else {
        return;
    };
    let resolved = resolve_object(document, &action);
    let (is_goto_action, destination_like) = match &resolved {
        Object::Dictionary(dict) => {
            let action_type = dict.get(b"S").ok().and_then(|value| value.as_name().ok());
            let is_goto = action_type.is_some_and(|name| name == b"GoTo");
            let destination_like = is_goto || (action_type.is_none() && dict.get(b"D").is_ok());
            (is_goto, destination_like)
        }
        Object::Array(_) | Object::Name(_) | Object::String(_, _) => (false, true),
        _ => return,
    };
    if !destination_like {
        return;
    }
    let Some((array, named)) = destination_array(document, &action) else {
        remove_open_action(document);
        return;
    };
    let page_kept = destination_page_id(document, &array).is_some_and(|id| kept.contains(&id));
    if !page_kept {
        remove_open_action(document);
        return;
    }
    if !named {
        return;
    }
    if is_goto_action {
        match &action {
            Object::Reference(id) => {
                if let Ok(dict) = document.get_dictionary_mut(*id) {
                    dict.set("D", Object::Array(array));
                }
            }
            _ => {
                if let Ok(catalog) = document.catalog_mut() {
                    let mut updated = match &resolved {
                        Object::Dictionary(dict) => dict.clone(),
                        _ => Dictionary::new(),
                    };
                    updated.set("D", Object::Array(array));
                    catalog.set("OpenAction", Object::Dictionary(updated));
                }
            }
        }
    } else if let Ok(catalog) = document.catalog_mut() {
        catalog.set("OpenAction", Object::Array(array));
    }
}

fn retain_pages_in_place(
    document: &mut Document,
    order: &[u32],
    cancel: &Cancellation,
) -> ToolResult<()> {
    let all_ids = page_ids(document);
    let total = all_ids.len();
    if total == 0 {
        return Err(PdfToolError::NoPages);
    }
    let order = validate_pages(order, total as u32)?;
    let kept_set: HashSet<ObjectId> = order.iter().map(|index| all_ids[*index as usize]).collect();
    let removed_any = order.len() != total;
    let reordered = removed_any
        || order
            .iter()
            .enumerate()
            .any(|(position, page)| position as u32 != *page);

    for &index in &order {
        cancel.check()?;
        materialize_inherited_page_attributes(document, all_ids[index as usize]);
    }
    let kept_page_ids: Vec<ObjectId> = order.iter().map(|index| all_ids[*index as usize]).collect();
    filter_links_on_pages(document, &kept_page_ids, &kept_set);

    let root_id = document
        .catalog()
        .ok()
        .and_then(|catalog| catalog.get(b"Pages").ok())
        .and_then(|object| object.as_reference().ok())
        .ok_or_else(|| PdfToolError::Parse("the PDF has no page tree".to_owned()))?;

    if removed_any {
        retain_open_action(document, &kept_set);
        if let Ok(catalog) = document.catalog_mut() {
            for key in [
                b"Outlines".as_slice(),
                b"Dests".as_slice(),
                b"PageLabels".as_slice(),
                b"StructTreeRoot".as_slice(),
                b"MarkInfo".as_slice(),
            ] {
                catalog.remove(key);
            }
        }
        remove_names_dests(document);
    } else if reordered {
        if let Ok(catalog) = document.catalog_mut() {
            catalog.remove(b"PageLabels");
        }
    }

    for (index, id) in all_ids.iter().enumerate() {
        if !order.contains(&(index as u32)) {
            document.delete_object(*id);
        }
    }

    let kids = kept_page_ids
        .iter()
        .map(|id| Object::Reference(*id))
        .collect::<Vec<_>>();
    {
        let root = document.get_dictionary_mut(root_id).map_err(|error| {
            PdfToolError::Parse(format!("failed to update the page tree ({error})"))
        })?;
        root.set("Kids", Object::Array(kids));
        root.set("Count", Object::Integer(kept_page_ids.len() as i64));
        root.remove(b"Parent");
    }
    for &page_id in &kept_page_ids {
        let page = document
            .get_dictionary_mut(page_id)
            .map_err(|error| PdfToolError::Parse(format!("failed to update a page ({error})")))?;
        page.set("Parent", Object::Reference(root_id));
        page.set("Type", "Page");
    }
    document.prune_objects();
    Ok(())
}

fn save_with_retained_pages(
    document: &Document,
    order: &[u32],
    cancel: &Cancellation,
) -> ToolResult<Vec<u8>> {
    let mut part = document.clone();
    retain_pages_in_place(&mut part, order, cancel)?;
    save_bytes(&mut part)
}

pub fn extract_pages(input: &Path, pages: &[u32], cancel: &Cancellation) -> ToolResult<Vec<u8>> {
    cancel.check()?;
    let document = load_for_edit(input)?;
    let total = document.get_pages().len() as u32;
    if total == 0 {
        return Err(PdfToolError::NoPages);
    }
    let pages = validate_pages(pages, total)?;
    save_with_retained_pages(&document, &pages, cancel)
}

pub fn delete_pages(input: &Path, pages: &[u32], cancel: &Cancellation) -> ToolResult<Vec<u8>> {
    cancel.check()?;
    let document = load_for_edit(input)?;
    let total = document.get_pages().len() as u32;
    if total == 0 {
        return Err(PdfToolError::NoPages);
    }
    let pages = validate_pages(pages, total)?;
    if pages.len() == total as usize {
        return Err(PdfToolError::InvalidRange(
            "Deleting every page would leave nothing; keep at least one page".to_owned(),
        ));
    }
    let deleted: HashSet<u32> = pages.into_iter().collect();
    let keep: Vec<u32> = (0..total).filter(|page| !deleted.contains(page)).collect();
    save_with_retained_pages(&document, &keep, cancel)
}

pub fn reorder_pages(input: &Path, order: &[u32], cancel: &Cancellation) -> ToolResult<Vec<u8>> {
    cancel.check()?;
    let document = load_for_edit(input)?;
    let total = document.get_pages().len() as u32;
    if total == 0 {
        return Err(PdfToolError::NoPages);
    }
    let order = validate_pages(order, total)?;
    if order.len() != total as usize {
        return Err(PdfToolError::ReorderNotPermutation);
    }
    save_with_retained_pages(&document, &order, cancel)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PageRange {
    /// Zero-based inclusive first page.
    pub start: u32,
    /// Zero-based inclusive last page.
    pub end: u32,
}

impl PageRange {
    pub fn pages(&self) -> impl Iterator<Item = u32> + '_ {
        self.start..=self.end
    }

    pub fn label(&self) -> String {
        if self.start == self.end {
            format!("Page {}", self.start + 1)
        } else {
            format!("Pages {}-{}", self.start + 1, self.end + 1)
        }
    }

    pub fn name_suffix(&self) -> String {
        if self.start == self.end {
            format!("page-{}", self.start + 1)
        } else {
            format!("pages-{}-{}", self.start + 1, self.end + 1)
        }
    }
}

/// Parse comma or whitespace separated 1-based page ranges such as
/// `1-3, 5, 8-10`.
pub fn parse_page_ranges(input: &str, page_count: u32) -> ToolResult<Vec<PageRange>> {
    if page_count == 0 {
        return Err(PdfToolError::NoPages);
    }
    let mut ranges = Vec::new();
    let tokens: Vec<&str> = input
        .split(|character: char| character == ',' || character.is_whitespace())
        .map(str::trim)
        .filter(|token| !token.is_empty())
        .collect();
    if tokens.is_empty() {
        return Err(PdfToolError::InvalidRange(
            "Enter page ranges like 1-3, 5".to_owned(),
        ));
    }
    for token in tokens {
        let (start_text, end_text) = match token.split_once('-') {
            Some((start, end)) => (start.trim(), end.trim()),
            None => (token, token),
        };
        let parse = |text: &str| -> ToolResult<u32> {
            if text.is_empty() || !text.chars().all(|character| character.is_ascii_digit()) {
                return Err(PdfToolError::InvalidRange(format!(
                    "“{token}” is not a page number or range like 1-3"
                )));
            }
            text.parse::<u32>().map_err(|_| {
                PdfToolError::InvalidRange(format!("“{token}” is not a valid page range"))
            })
        };
        let start = parse(start_text)?;
        let end = parse(end_text)?;
        if start == 0 || end == 0 {
            return Err(PdfToolError::InvalidRange(format!(
                "Pages are numbered from 1; “{token}” starts at 0"
            )));
        }
        if start > end {
            return Err(PdfToolError::InvalidRange(format!(
                "Range “{token}” runs backwards; write it from the smaller page to the larger page"
            )));
        }
        if end > page_count {
            return Err(PdfToolError::InvalidRange(format!(
                "Range “{token}” goes past this {page_count}-page PDF"
            )));
        }
        ranges.push(PageRange {
            start: start - 1,
            end: end - 1,
        });
    }
    Ok(ranges)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SplitMode {
    EveryPage,
    Ranges(Vec<PageRange>),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GeneratedPart {
    pub label: String,
    pub name_suffix: String,
    pub bytes: Vec<u8>,
    pub page_count: u32,
}

pub fn split_pdf(
    input: &Path,
    mode: &SplitMode,
    cancel: &Cancellation,
) -> ToolResult<Vec<GeneratedPart>> {
    cancel.check()?;
    let document = load_for_edit(input)?;
    let total = document.get_pages().len() as u32;
    if total == 0 {
        return Err(PdfToolError::NoPages);
    }
    let ranges = match mode {
        SplitMode::EveryPage => (0..total)
            .map(|page| PageRange {
                start: page,
                end: page,
            })
            .collect::<Vec<_>>(),
        SplitMode::Ranges(ranges) => {
            if ranges.is_empty() {
                return Err(PdfToolError::InvalidRange(
                    "Enter page ranges like 1-3, 5".to_owned(),
                ));
            }
            for range in ranges {
                if range.start > range.end || range.end >= total {
                    return Err(PdfToolError::InvalidRange(format!(
                        "Range {} is outside this {}-page PDF",
                        range.label(),
                        total
                    )));
                }
            }
            ranges.clone()
        }
    };
    let mut parts = Vec::with_capacity(ranges.len());
    for range in ranges {
        cancel.check()?;
        let pages: Vec<u32> = range.pages().collect();
        let bytes = save_with_retained_pages(&document, &pages, cancel)?;
        parts.push(GeneratedPart {
            label: range.label(),
            name_suffix: range.name_suffix(),
            page_count: pages.len() as u32,
            bytes,
        });
    }
    Ok(parts)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MergeSource {
    pub path: PathBuf,
    /// Zero-based page indices in output order. `None` keeps every page.
    pub pages: Option<Vec<u32>>,
}

fn selected_pages(document: &Document, pages: Option<&Vec<u32>>) -> ToolResult<Vec<u32>> {
    let total = document.get_pages().len() as u32;
    if total == 0 {
        return Err(PdfToolError::NoPages);
    }
    match pages {
        Some(pages) => validate_pages(pages, total),
        None => Ok((0..total).collect()),
    }
}

fn clone_object_into(
    source: &Document,
    target: &mut Document,
    map: &mut HashMap<ObjectId, ObjectId>,
    object: &Object,
    source_pages: &HashSet<ObjectId>,
    selected_pages: &HashSet<ObjectId>,
) -> ToolResult<Option<Object>> {
    Ok(match object {
        Object::Reference(id) => {
            if let Some(new_id) = map.get(id) {
                Some(Object::Reference(*new_id))
            } else if source_pages.contains(id) && !selected_pages.contains(id) {
                None
            } else {
                let source_object = source
                    .get_object(*id)
                    .map_err(|error| {
                        PdfToolError::Parse(format!("broken object reference ({error})"))
                    })?
                    .clone();
                let new_id = target.new_object_id();
                map.insert(*id, new_id);
                match clone_object_into(
                    source,
                    target,
                    map,
                    &source_object,
                    source_pages,
                    selected_pages,
                )? {
                    Some(cloned) => {
                        target.objects.insert(new_id, cloned);
                        Some(Object::Reference(new_id))
                    }
                    None => {
                        map.remove(id);
                        None
                    }
                }
            }
        }
        Object::Array(array) => {
            let mut cloned = Vec::with_capacity(array.len());
            for item in array {
                if let Some(cloned_item) =
                    clone_object_into(source, target, map, item, source_pages, selected_pages)?
                {
                    cloned.push(cloned_item);
                }
            }
            Some(Object::Array(cloned))
        }
        Object::Dictionary(dict) => {
            let mut cloned = Dictionary::new();
            for (key, value) in dict.iter() {
                if key.as_slice() == b"Parent" {
                    continue;
                }
                if let Some(cloned_value) =
                    clone_object_into(source, target, map, value, source_pages, selected_pages)?
                {
                    cloned.set(key.clone(), cloned_value);
                }
            }
            Some(Object::Dictionary(cloned))
        }
        Object::Stream(stream) => {
            let mut cloned_dict = Dictionary::new();
            for (key, value) in stream.dict.iter() {
                if key.as_slice() == b"Parent" {
                    continue;
                }
                if let Some(cloned_value) =
                    clone_object_into(source, target, map, value, source_pages, selected_pages)?
                {
                    cloned_dict.set(key.clone(), cloned_value);
                }
            }
            Some(Object::Stream(Stream::new(
                cloned_dict,
                stream.content.clone(),
            )))
        }
        other => Some(other.clone()),
    })
}

fn append_source_pages(
    target: &mut Document,
    source: &Document,
    order: &[u32],
    cancel: &Cancellation,
) -> ToolResult<usize> {
    let source_ids = page_ids(source);
    let source_pages: HashSet<ObjectId> = source_ids.iter().copied().collect();
    let selected_ids: Vec<ObjectId> = order
        .iter()
        .map(|index| source_ids[*index as usize])
        .collect();
    let kept_set: HashSet<ObjectId> = selected_ids.iter().copied().collect();
    let mut prepared = source.clone();
    filter_links_on_pages(&mut prepared, &selected_ids, &kept_set);

    let mut map = HashMap::new();
    let mut new_ids = Vec::with_capacity(selected_ids.len());
    for &source_id in &selected_ids {
        let new_id = target.new_object_id();
        map.insert(source_id, new_id);
        new_ids.push(new_id);
    }
    for (&source_id, &new_id) in selected_ids.iter().zip(new_ids.iter()) {
        cancel.check()?;
        materialize_inherited_page_attributes(&mut prepared, source_id);
        let mut page = prepared
            .get_dictionary(source_id)
            .map_err(|error| {
                PdfToolError::Parse(format!("failed to read a source page ({error})"))
            })?
            .clone();
        page.remove(b"Parent");
        let mut cloned = Dictionary::new();
        for (key, value) in page.iter() {
            if let Some(cloned_value) =
                clone_object_into(&prepared, target, &mut map, value, &source_pages, &kept_set)?
            {
                cloned.set(key.clone(), cloned_value);
            }
        }
        cloned.set("Type", "Page");
        target.objects.insert(new_id, Object::Dictionary(cloned));
    }

    let root_id = target
        .catalog()
        .ok()
        .and_then(|catalog| catalog.get(b"Pages").ok())
        .and_then(|object| object.as_reference().ok())
        .ok_or_else(|| PdfToolError::Parse("the PDF has no page tree".to_owned()))?;
    let mut kids = target
        .get_dictionary(root_id)
        .ok()
        .and_then(|root| root.get(b"Kids").ok())
        .and_then(|kids| kids.as_array().ok())
        .cloned()
        .unwrap_or_default();
    kids.extend(new_ids.iter().map(|id| Object::Reference(*id)));
    let count = kids.len() as i64;
    {
        let root = target.get_dictionary_mut(root_id).map_err(|error| {
            PdfToolError::Parse(format!("failed to update the page tree ({error})"))
        })?;
        root.set("Kids", Object::Array(kids));
        root.set("Count", Object::Integer(count));
    }
    for &new_id in &new_ids {
        let page = target
            .get_dictionary_mut(new_id)
            .map_err(|error| PdfToolError::Parse(format!("failed to update a page ({error})")))?;
        page.set("Parent", Object::Reference(root_id));
    }
    Ok(new_ids.len())
}

pub fn merge_pdfs(sources: &[MergeSource], cancel: &Cancellation) -> ToolResult<Vec<u8>> {
    cancel.check()?;
    if sources.is_empty() {
        return Err(PdfToolError::EmptyInput);
    }
    let first = load_for_edit(&sources[0].path)?;
    let first_order = selected_pages(&first, sources[0].pages.as_ref())?;
    let mut merged = first;
    retain_pages_in_place(&mut merged, &first_order, cancel)?;
    for source in &sources[1..] {
        cancel.check()?;
        let document = load_for_edit(&source.path)?;
        let order = selected_pages(&document, source.pages.as_ref())?;
        append_source_pages(&mut merged, &document, &order, cancel)?;
    }
    merged.prune_objects();
    save_bytes(&mut merged)
}

fn ensure_file_id(document: &mut Document) -> ToolResult<()> {
    let valid = document
        .trailer
        .get(b"ID")
        .ok()
        .and_then(|object| object.as_array().ok())
        .is_some_and(|array| {
            array.len() >= 2
                && array
                    .iter()
                    .all(|element| matches!(element, Object::String(bytes, _) if !bytes.is_empty()))
        });
    if valid {
        return Ok(());
    }
    let mut id = [0u8; 16];
    getrandom::fill(&mut id).map_err(|_| {
        PdfToolError::Encryption("Could not read secure random bytes for encryption".to_owned())
    })?;
    document.trailer.set(
        "ID",
        Object::Array(vec![
            Object::String(id.to_vec(), lopdf::StringFormat::Hexadecimal),
            Object::String(id.to_vec(), lopdf::StringFormat::Hexadecimal),
        ]),
    );
    Ok(())
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PdfEncryption {
    Aes256,
    Aes128,
}

pub fn protect_pdf(
    input: &Path,
    password: &str,
    encryption: PdfEncryption,
    cancel: &Cancellation,
) -> ToolResult<Vec<u8>> {
    cancel.check()?;
    if password.is_empty() {
        return Err(PdfToolError::InvalidPassword(
            "Enter a password to protect the copy".to_owned(),
        ));
    }
    if password.len() > 127 {
        return Err(PdfToolError::InvalidPassword(
            "The PDF security handler accepts passwords up to 127 bytes".to_owned(),
        ));
    }
    let mut document = load_for_edit(input)?;
    let expected_pages = document.get_pages().len();
    let mut key = [0u8; 32];
    if encryption == PdfEncryption::Aes256 {
        getrandom::fill(&mut key).map_err(|_| {
            PdfToolError::Encryption("Could not read secure random bytes for encryption".to_owned())
        })?;
    }
    ensure_file_id(&mut document)?;
    let state = {
        let build = |document: &Document| -> ToolResult<EncryptionState> {
            let version = match encryption {
                PdfEncryption::Aes256 => {
                    let crypt_filter: Arc<dyn CryptFilter> = Arc::new(Aes256CryptFilter);
                    EncryptionVersion::V5 {
                        encrypt_metadata: true,
                        crypt_filters: BTreeMap::from([(b"StdCF".to_vec(), crypt_filter)]),
                        file_encryption_key: &key,
                        stream_filter: b"StdCF".to_vec(),
                        string_filter: b"StdCF".to_vec(),
                        owner_password: password,
                        user_password: password,
                        permissions: Permissions::all(),
                    }
                }
                PdfEncryption::Aes128 => {
                    let crypt_filter: Arc<dyn CryptFilter> = Arc::new(Aes128CryptFilter);
                    EncryptionVersion::V4 {
                        document,
                        encrypt_metadata: true,
                        crypt_filters: BTreeMap::from([(b"StdCF".to_vec(), crypt_filter)]),
                        stream_filter: b"StdCF".to_vec(),
                        string_filter: b"StdCF".to_vec(),
                        owner_password: password,
                        user_password: password,
                        permissions: Permissions::all(),
                    }
                }
            };
            EncryptionState::try_from(version).map_err(|error| match error {
                lopdf::Error::Decryption(lopdf::encryption::DecryptionError::StringPrep(_)) => {
                    PdfToolError::InvalidPassword(
                        "The password contains characters the PDF security handler does not allow"
                            .to_owned(),
                    )
                }
                other => {
                    PdfToolError::Encryption(format!("Could not prepare PDF encryption ({other})"))
                }
            })
        };
        build(&document)?
    };
    match encryption {
        PdfEncryption::Aes256 => document.version = "2.0".to_owned(),
        PdfEncryption::Aes128 => ensure_version_at_least(&mut document, 1, 7),
    }
    cancel.check()?;
    document
        .encrypt(&state)
        .map_err(|_| PdfToolError::Encryption("Could not encrypt the PDF copy".to_owned()))?;
    let mut output = Vec::new();
    document.save_to(&mut output).map_err(|_| {
        PdfToolError::Encryption("Could not write the encrypted PDF copy".to_owned())
    })?;
    let verified =
        Document::load_mem_with_options(&output, lopdf::LoadOptions::with_password(password))
            .map_err(|_| {
                PdfToolError::Encryption("Could not verify the encrypted PDF copy".to_owned())
            })?;
    if verified.get_pages().len() != expected_pages {
        return Err(PdfToolError::Encryption(
            "The encrypted PDF copy did not verify; no file was written".to_owned(),
        ));
    }
    Ok(output)
}

pub(crate) fn content_stream(bytes: Vec<u8>) -> Stream {
    Stream::new(Dictionary::new(), bytes).with_compression(true)
}

pub(crate) fn append_page_content(
    document: &mut Document,
    page_id: ObjectId,
    content: Vec<u8>,
) -> ToolResult<()> {
    let existing = document
        .get_dictionary(page_id)
        .ok()
        .and_then(|page| page.get(b"Contents").ok().cloned());
    let mut contents: Vec<Object> = match existing {
        Some(Object::Reference(id)) => match document.get_object(id) {
            Ok(Object::Array(array)) => array.clone(),
            _ => vec![Object::Reference(id)],
        },
        Some(Object::Array(array)) => array,
        Some(other @ Object::Stream(_)) => vec![other],
        _ => Vec::new(),
    };
    let isolate_open = document.add_object(Object::Stream(content_stream(b"q\n".to_vec())));
    let mut overlay = b"\nQ\n".to_vec();
    overlay.extend_from_slice(&content);
    let stream_id = document.add_object(Object::Stream(content_stream(overlay)));
    let mut isolated = Vec::with_capacity(contents.len() + 2);
    isolated.push(Object::Reference(isolate_open));
    isolated.append(&mut contents);
    isolated.push(Object::Reference(stream_id));
    let page = document
        .get_dictionary_mut(page_id)
        .map_err(|error| PdfToolError::Parse(format!("failed to update a page ({error})")))?;
    page.set("Contents", Object::Array(isolated));
    Ok(())
}

pub(crate) fn insert_page_resource(
    document: &mut Document,
    page_id: ObjectId,
    category: &str,
    preferred: &str,
    object_id: ObjectId,
) -> ToolResult<Vec<u8>> {
    let mut resources = inherited_object(document, page_id, b"Resources")
        .and_then(|object| resolve_dict(document, &object))
        .unwrap_or_else(Dictionary::new);
    let mut group = resources
        .get(category.as_bytes())
        .ok()
        .and_then(|object| resolve_dict(document, &object))
        .unwrap_or_else(Dictionary::new);
    let mut name = preferred.to_owned();
    let mut suffix = 1;
    while group.has(name.as_bytes()) {
        suffix += 1;
        name = format!("{preferred}{suffix}");
    }
    group.set(name.clone(), Object::Reference(object_id));
    resources.set(category, Object::Dictionary(group));
    let page = document
        .get_dictionary_mut(page_id)
        .map_err(|error| PdfToolError::Parse(format!("failed to update a page ({error})")))?;
    page.set("Resources", Object::Dictionary(resources));
    Ok(name.into_bytes())
}
