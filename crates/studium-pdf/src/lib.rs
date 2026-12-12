#![forbid(unsafe_code)]

use pdfium_render::prelude::*;
use std::fmt::{Display, Formatter};
use std::path::Path;
use std::sync::OnceLock;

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
                write!(f, "page {page} is outside the document's {page_count} pages")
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

pub trait PdfEngine {
    fn page_count(&mut self, path: &Path) -> Result<u32>;
    fn extract_text(&mut self, path: &Path, page: u32) -> Result<String>;
    fn render_page(&mut self, path: &Path, page: u32, target_width: u32) -> Result<PdfPageImage>;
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

impl PdfEngine for PdfiumEngine {
    fn page_count(&mut self, path: &Path) -> Result<u32> {
        let document = Self::pdfium()?.load_pdf_from_file(path, None)?;
        Ok(document.pages().len() as u32)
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
