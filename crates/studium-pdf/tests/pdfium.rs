use std::path::Path;
use studium_pdf::{PageImageCache, PdfEngine, PdfPageImage, PdfRenderService, PdfiumEngine};

fn fixture() -> &'static Path {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/text.pdf")
        .leak()
}

fn outline_fixture() -> &'static Path {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/outline.pdf")
        .leak()
}

fn engine_or_skip() -> Option<PdfiumEngine> {
    PdfiumEngine::availability().ok()?;
    Some(PdfiumEngine)
}

#[test]
fn pdfium_extracts_text_when_engine_is_available() {
    let Some(mut engine) = engine_or_skip() else {
        eprintln!(
            "skipping: PDFium is not available; run scripts/fetch-pdfium.sh and set STUDIUM_PDFIUM_LIBRARY"
        );
        return;
    };
    assert_eq!(engine.page_count(fixture()).unwrap(), 1);
    let text = engine.extract_text(fixture(), 0).unwrap();
    assert!(
        text.contains("Memory safety in systems research"),
        "{text:?}"
    );
    assert!(engine.extract_text(fixture(), 1).is_err());
}

#[test]
fn pdfium_renders_rgba_when_engine_is_available() {
    let Some(mut engine) = engine_or_skip() else {
        eprintln!(
            "skipping: PDFium is not available; run scripts/fetch-pdfium.sh and set STUDIUM_PDFIUM_LIBRARY"
        );
        return;
    };
    let page = engine.render_page(fixture(), 0, 256).unwrap();
    assert!(page.width > 0);
    assert!(page.height > 0);
    assert_eq!(
        page.rgba.len(),
        page.width as usize * page.height as usize * 4
    );
}

#[test]
fn positioned_text_has_top_left_coordinates_when_engine_is_available() {
    let Some(mut engine) = engine_or_skip() else {
        eprintln!("skipping: PDFium is not available");
        return;
    };
    let glyphs = engine.extract_text_positions(fixture(), 0).unwrap();
    assert!(!glyphs.is_empty());
    let memory: String = glyphs.iter().map(|glyph| glyph.character).collect();
    assert!(memory.contains("Memory safety"), "{memory:?}");
    assert!(
        glyphs
            .iter()
            .all(|glyph| glyph.width >= 0.0 && glyph.height >= 0.0)
    );
    assert!(glyphs.iter().all(|glyph| glyph.y >= 0.0));
}

#[test]
fn page_cache_evicts_by_memory_budget_and_recency() {
    let path = Path::new("paper.pdf");
    let image = |byte: u8| PdfPageImage {
        width: 2,
        height: 2,
        rgba: vec![byte; 16],
    };
    let mut cache = PageImageCache::new(32);
    cache.insert(path, 0, 256, image(1));
    cache.insert(path, 1, 256, image(2));
    assert_eq!(cache.len(), 2);
    assert!(
        cache.get(path, 0, 256).is_some(),
        "first page becomes most recently used"
    );
    cache.insert(path, 2, 256, image(3));
    assert!(cache.get(path, 0, 256).is_some());
    assert!(cache.get(path, 2, 256).is_some());
    assert!(
        cache.get(path, 1, 256).is_none(),
        "least recently used page was evicted"
    );
    assert!(cache.bytes() <= 32);
}

#[test]
fn pdfium_extracts_hierarchical_outline_destinations() {
    let Some(mut engine) = engine_or_skip() else {
        eprintln!("skipping: PDFium is not available");
        return;
    };
    let outline = engine.outline(outline_fixture()).unwrap();
    assert_eq!(
        outline,
        vec![
            studium_pdf::PdfOutlineEntry {
                title: "Chapter 1".into(),
                page: Some(0),
                depth: 0,
            },
            studium_pdf::PdfOutlineEntry {
                title: "Chapter 2".into(),
                page: Some(1),
                depth: 0,
            },
            studium_pdf::PdfOutlineEntry {
                title: "Section 2.1".into(),
                page: Some(1),
                depth: 1,
            },
        ]
    );
}

#[test]
fn render_service_returns_page_when_engine_is_available() {
    if engine_or_skip().is_none() {
        eprintln!("skipping: PDFium is not available");
        return;
    }
    let service = PdfRenderService::new(1);
    let ticket = service.render(fixture(), 0, 256);
    let page = ticket.wait().unwrap();
    assert!(page.width > 0);
    assert_eq!(
        page.rgba.len(),
        page.width as usize * page.height as usize * 4
    );
}
