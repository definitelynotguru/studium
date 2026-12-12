use std::path::Path;
use studium_pdf::{PdfEngine, PdfiumEngine};

fn fixture() -> &'static Path {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/text.pdf").leak()
}

fn engine_or_skip() -> Option<PdfiumEngine> {
    PdfiumEngine::availability().ok()?;
    Some(PdfiumEngine)
}

#[test]
fn pdfium_extracts_text_when_engine_is_available() {
    let Some(mut engine) = engine_or_skip() else {
        eprintln!("skipping: PDFium is not available; run scripts/fetch-pdfium.sh and set STUDIUM_PDFIUM_LIBRARY");
        return;
    };
    assert_eq!(engine.page_count(fixture()).unwrap(), 1);
    let text = engine.extract_text(fixture(), 0).unwrap();
    assert!(text.contains("Memory safety in systems research"), "{text:?}");
    assert!(engine.extract_text(fixture(), 1).is_err());
}

#[test]
fn pdfium_renders_rgba_when_engine_is_available() {
    let Some(mut engine) = engine_or_skip() else {
        eprintln!("skipping: PDFium is not available; run scripts/fetch-pdfium.sh and set STUDIUM_PDFIUM_LIBRARY");
        return;
    };
    let page = engine.render_page(fixture(), 0, 256).unwrap();
    assert!(page.width > 0);
    assert!(page.height > 0);
    assert_eq!(page.rgba.len(), page.width as usize * page.height as usize * 4);
}
