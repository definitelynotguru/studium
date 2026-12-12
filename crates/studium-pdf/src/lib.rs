#![forbid(unsafe_code)]

use thiserror::Error;

pub type Result<T> = std::result::Result<T, PdfError>;

#[derive(Debug, Error)]
pub enum PdfError {
    #[error("PDF engine is not configured: {0}")]
    Unconfigured(String),
}

/// Narrow seam for the future asynchronous PDFium renderer.
pub trait PdfEngine {
    fn page_count(&mut self, path: &std::path::Path) -> Result<u32>;
    fn extract_text(&mut self, path: &std::path::Path, page: u32) -> Result<String>;
}
