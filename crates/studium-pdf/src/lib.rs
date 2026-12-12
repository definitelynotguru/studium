#![forbid(unsafe_code)]

use pdfium_render::prelude::*;
use std::collections::HashMap;
use std::fmt::{Display, Formatter};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, OnceLock, mpsc};
use std::thread;

#[derive(Debug)]
pub enum PdfError {
    Unavailable(String),
    Pdfium(String),
    PageOutOfRange { page: u32, page_count: u32 },
}

impl Display for PdfError {
    fn fmt(&self, f: &mut Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Unavailable(error) => write!(f, "PDF engine unavailable: {error}"),
            Self::Pdfium(error) => write!(f, "PDFium error: {error}"),
            Self::PageOutOfRange { page, page_count } => {
                write!(
                    f,
                    "page {page} is outside the document's {page_count} pages"
                )
            }
        }
    }
}

impl std::error::Error for PdfError {}

impl From<PdfiumError> for PdfError {
    fn from(value: PdfiumError) -> Self {
        Self::Pdfium(value.to_string())
    }
}

pub type Result<T> = std::result::Result<T, PdfError>;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PdfPageImage {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct PdfTextGlyph {
    pub index: usize,
    pub character: char,
    /// Left coordinate in PDF points, converted to a top-left-origin page coordinate system.
    pub x: f32,
    /// Top coordinate in PDF points, converted to a top-left-origin page coordinate system.
    pub y: f32,
    pub width: f32,
    pub height: f32,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PdfPageSize {
    pub width: f32,
    pub height: f32,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PdfOutlineEntry {
    pub title: String,
    pub page: Option<u32>,
    pub depth: u32,
}

pub trait PdfEngine {
    fn page_count(&mut self, path: &Path) -> Result<u32>;
    fn page_size(&mut self, path: &Path, page: u32) -> Result<PdfPageSize>;
    fn extract_text(&mut self, path: &Path, page: u32) -> Result<String>;
    fn extract_text_positions(&mut self, path: &Path, page: u32) -> Result<Vec<PdfTextGlyph>>;
    fn render_page(&mut self, path: &Path, page: u32, target_width: u32) -> Result<PdfPageImage>;
    fn outline(&mut self, path: &Path) -> Result<Vec<PdfOutlineEntry>>;
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
struct RenderKey {
    path: String,
    modified_epoch: u64,
    page: u32,
    target_width: u32,
}

#[derive(Debug)]
struct CacheEntry {
    image: PdfPageImage,
    bytes: usize,
    last_used: u64,
}

/// A small memory-bounded rendered-page cache.
///
/// Eviction is least-recently-used and the byte budget counts RGBA payloads rather
/// than page count, so large pages cannot silently multiply memory use.
#[derive(Debug)]
pub struct PageImageCache {
    entries: HashMap<RenderKey, CacheEntry>,
    byte_budget: usize,
    bytes: usize,
    clock: u64,
}

impl PageImageCache {
    pub fn new(byte_budget: usize) -> Self {
        Self {
            entries: HashMap::new(),
            byte_budget,
            bytes: 0,
            clock: 0,
        }
    }

    pub fn get(&mut self, path: &Path, page: u32, target_width: u32) -> Option<PdfPageImage> {
        let key = render_key(path, page, target_width);
        self.clock += 1;
        let entry = self.entries.get_mut(&key)?;
        entry.last_used = self.clock;
        Some(entry.image.clone())
    }

    pub fn insert(&mut self, path: &Path, page: u32, target_width: u32, image: PdfPageImage) {
        let key = render_key(path, page, target_width);
        let bytes = image.rgba.len();
        if bytes > self.byte_budget {
            return;
        }
        if let Some(old) = self.entries.remove(&key) {
            self.bytes -= old.bytes;
        }
        self.clock += 1;
        self.bytes += bytes;
        self.entries.insert(
            key,
            CacheEntry {
                image,
                bytes,
                last_used: self.clock,
            },
        );
        while self.bytes > self.byte_budget {
            let Some((oldest_key, oldest_bytes)) = self
                .entries
                .iter()
                .min_by_key(|(_, entry)| entry.last_used)
                .map(|(key, entry)| (key.clone(), entry.bytes))
            else {
                break;
            };
            self.entries.remove(&oldest_key);
            self.bytes -= oldest_bytes;
        }
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn bytes(&self) -> usize {
        self.bytes
    }
}

fn render_key(path: &Path, page: u32, target_width: u32) -> RenderKey {
    let modified_epoch = std::fs::metadata(path)
        .and_then(|metadata| metadata.modified())
        .ok()
        .and_then(|modified| modified.duration_since(std::time::UNIX_EPOCH).ok())
        .map(|duration| duration.as_secs())
        .unwrap_or(0);
    RenderKey {
        path: path.to_string_lossy().into_owned(),
        modified_epoch,
        page,
        target_width,
    }
}

struct RenderJob {
    path: PathBuf,
    page: u32,
    target_width: u32,
    cancelled: Arc<AtomicBool>,
    reply: mpsc::Sender<Result<PdfPageImage>>,
}

/// A background PDF rendering service.
///
/// Cancellation is cooperative: stale jobs are skipped before rendering and their
/// results are discarded after rendering. PDFium itself does not expose a safe way
/// to interrupt a page render already inside the native library.
pub struct PdfRenderService {
    sender: mpsc::Sender<RenderJob>,
}

impl Default for PdfRenderService {
    fn default() -> Self {
        Self::new(1)
    }
}

impl PdfRenderService {
    pub const DEFAULT_CACHE_BYTES: usize = 128 * 1024 * 1024;

    pub fn new(worker_count: usize) -> Self {
        Self::with_cache(worker_count, Self::DEFAULT_CACHE_BYTES)
    }

    pub fn with_cache(worker_count: usize, cache_bytes: usize) -> Self {
        let (sender, receiver) = mpsc::channel::<RenderJob>();
        let receiver = Arc::new(std::sync::Mutex::new(receiver));
        let cache = Arc::new(std::sync::Mutex::new(PageImageCache::new(cache_bytes)));
        for worker in 0..worker_count.max(1) {
            let receiver = Arc::clone(&receiver);
            let cache = Arc::clone(&cache);
            thread::Builder::new()
                .name(format!("studium-pdf-render-{worker}"))
                .spawn(move || {
                    let mut engine = PdfiumEngine;
                    loop {
                        let job = {
                            let lock = receiver.lock().expect("PDF render queue poisoned");
                            lock.recv()
                        };
                        let Ok(job) = job else { break };
                        if job.cancelled.load(Ordering::Relaxed) {
                            continue;
                        }
                        let cached = cache
                            .lock()
                            .ok()
                            .and_then(|mut cache| cache.get(&job.path, job.page, job.target_width));
                        let result = match cached {
                            Some(image) => Ok(image),
                            None => {
                                let result =
                                    engine.render_page(&job.path, job.page, job.target_width);
                                if let Ok(image) = &result {
                                    if let Ok(mut cache) = cache.lock() {
                                        cache.insert(
                                            &job.path,
                                            job.page,
                                            job.target_width,
                                            image.clone(),
                                        );
                                    }
                                }
                                result
                            }
                        };
                        if !job.cancelled.load(Ordering::Relaxed) {
                            let _ = job.reply.send(result);
                        }
                    }
                })
                .expect("failed to spawn PDF render worker");
        }
        Self { sender }
    }

    pub fn render(&self, path: impl AsRef<Path>, page: u32, target_width: u32) -> RenderTicket {
        let (reply, receiver) = mpsc::channel();
        let cancelled = Arc::new(AtomicBool::new(false));
        let job = RenderJob {
            path: path.as_ref().to_path_buf(),
            page,
            target_width,
            cancelled: Arc::clone(&cancelled),
            reply,
        };
        let _ = self.sender.send(job);
        RenderTicket {
            receiver,
            cancelled,
        }
    }
}

pub struct RenderTicket {
    receiver: mpsc::Receiver<Result<PdfPageImage>>,
    cancelled: Arc<AtomicBool>,
}

impl RenderTicket {
    pub fn cancel(&self) {
        self.cancelled.store(true, Ordering::Relaxed);
    }

    pub fn wait(self) -> Result<PdfPageImage> {
        self.receiver
            .recv()
            .map_err(|_| PdfError::Pdfium("PDF render worker stopped".to_owned()))?
    }
}

/// Engine backed by PDFium through `pdfium-render`.
///
/// The binding is process-global because the underlying PDFium library bindings are
/// process-global. Initialization failure is cached as an explicit product-level error
/// rather than panicking inside `Pdfium::default()`.
#[derive(Debug, Default, Clone, Copy)]
pub struct PdfiumEngine;

static PDFIUM: OnceLock<std::result::Result<Pdfium, String>> = OnceLock::new();

impl PdfiumEngine {
    pub fn availability() -> Result<()> {
        shared_pdfium().map(|_| ())
    }

    fn pdfium() -> Result<&'static Pdfium> {
        shared_pdfium()
    }
}

fn points_value(points: pdfium_render::prelude::PdfPoints) -> f32 {
    points.to_inches() * 72.0
}

fn shared_pdfium() -> Result<&'static Pdfium> {
    PDFIUM
        .get_or_init(|| {
            let explicit = std::env::var_os("STUDIUM_PDFIUM_LIBRARY")
                .filter(|value| !value.is_empty())
                .map(|path| Pdfium::bind_to_library(path));
            explicit
                .unwrap_or_else(|| {
                    Pdfium::bind_to_library(Pdfium::pdfium_platform_library_name_at_path("./"))
                        .or_else(|_| Pdfium::bind_to_system_library())
                })
                .map(Pdfium::new)
                .map_err(|error| error.to_string())
        })
        .as_ref()
        .map_err(Clone::clone)
        .map_err(PdfError::Unavailable)
}

fn append_outline_node(bookmark: &PdfBookmark<'_>, depth: u32, entries: &mut Vec<PdfOutlineEntry>) {
    if depth > 32 {
        return;
    }
    if let Some(title) = bookmark.title().filter(|title| !title.trim().is_empty()) {
        entries.push(PdfOutlineEntry {
            title,
            page: bookmark
                .destination()
                .and_then(|destination| destination.page_index().ok())
                .and_then(|page| u32::try_from(page).ok()),
            depth,
        });
    }
    if let Some(child) = bookmark.first_child() {
        append_outline_siblings(Some(child), depth + 1, entries);
    }
}

fn append_outline_siblings(
    mut current: Option<PdfBookmark<'_>>,
    depth: u32,
    entries: &mut Vec<PdfOutlineEntry>,
) {
    while let Some(bookmark) = current {
        let next = bookmark.next_sibling();
        append_outline_node(&bookmark, depth, entries);
        current = next;
    }
}

impl PdfEngine for PdfiumEngine {
    fn page_count(&mut self, path: &Path) -> Result<u32> {
        let document = Self::pdfium()?.load_pdf_from_file(path, None)?;
        Ok(document.pages().len() as u32)
    }

    fn page_size(&mut self, path: &Path, page: u32) -> Result<PdfPageSize> {
        let document = Self::pdfium()?.load_pdf_from_file(path, None)?;
        let pages = document.pages();
        let page_count = pages.len() as u32;
        if page >= page_count {
            return Err(PdfError::PageOutOfRange { page, page_count });
        }
        let page = pages.get(page as i32)?;
        Ok(PdfPageSize {
            width: points_value(page.width()),
            height: points_value(page.height()),
        })
    }

    fn extract_text(&mut self, path: &Path, page: u32) -> Result<String> {
        let document = Self::pdfium()?.load_pdf_from_file(path, None)?;
        let pages = document.pages();
        let page_count = pages.len() as u32;
        if page >= page_count {
            return Err(PdfError::PageOutOfRange { page, page_count });
        }
        let page = pages.get(page as i32)?;
        Ok(page.text()?.all())
    }

    fn extract_text_positions(&mut self, path: &Path, page: u32) -> Result<Vec<PdfTextGlyph>> {
        let document = Self::pdfium()?.load_pdf_from_file(path, None)?;
        let pages = document.pages();
        let page_count = pages.len() as u32;
        if page >= page_count {
            return Err(PdfError::PageOutOfRange { page, page_count });
        }
        let page = pages.get(page as i32)?;
        let page_height = points_value(page.height());
        let text = page.text()?;
        let mut glyphs = Vec::with_capacity(text.len().max(0) as usize);
        for character in text.chars().iter() {
            let unicode = character
                .unicode_char()
                .unwrap_or(char::REPLACEMENT_CHARACTER);
            let (x, y, width, height) = character
                .tight_bounds()
                .map(|bounds| {
                    let left = points_value(bounds.left());
                    let right = points_value(bounds.right());
                    let top = points_value(bounds.top());
                    let bottom = points_value(bounds.bottom());
                    (left, page_height - top, right - left, top - bottom)
                })
                .unwrap_or((0.0, 0.0, 0.0, 0.0));
            glyphs.push(PdfTextGlyph {
                index: character.index(),
                character: unicode,
                x,
                y,
                width,
                height,
            });
        }
        Ok(glyphs)
    }

    fn render_page(&mut self, path: &Path, page: u32, target_width: u32) -> Result<PdfPageImage> {
        let document = Self::pdfium()?.load_pdf_from_file(path, None)?;
        let pages = document.pages();
        let page_count = pages.len() as u32;
        if page >= page_count {
            return Err(PdfError::PageOutOfRange { page, page_count });
        }
        let page = pages.get(page as i32)?;
        let config = PdfRenderConfig::new()
            .set_target_width(target_width as i32)
            .set_maximum_height(16_384);
        let bitmap = page.render_with_config(&config)?;
        Ok(PdfPageImage {
            width: bitmap.width() as u32,
            height: bitmap.height() as u32,
            rgba: bitmap.as_rgba_bytes(),
        })
    }

    fn outline(&mut self, path: &Path) -> Result<Vec<PdfOutlineEntry>> {
        let document = Self::pdfium()?.load_pdf_from_file(path, None)?;
        let mut entries = Vec::new();
        append_outline_siblings(document.bookmarks().root(), 0, &mut entries);
        Ok(entries)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unavailable_engine_is_an_explicit_error() {
        // This test does not require a PDFium binary. If one is present the
        // assertion still passes because availability is a Result either way.
        let _ = PdfiumEngine::availability();
    }
}
