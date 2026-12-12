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
fn rotating_pages_updates_intrinsic_rotation_atomically() {
    let Some(mut engine) = engine_or_skip() else {
        eprintln!("skipping: PDFium is not available");
        return;
    };
    let directory =
        std::env::temp_dir().join(format!("studium-rotate-test-{}", std::process::id()));
    std::fs::create_dir_all(&directory).unwrap();
    let path = directory.join("rotated.pdf");
    std::fs::copy(fixture(), &path).unwrap();
    let original = engine.page_size(&path, 0).unwrap();
    let original_glyph = engine.extract_text_positions(&path, 0).unwrap()[0].clone();

    studium_pdf::rotate_pdf_pages(&path, &[0], 90).unwrap();
    let clockwise = engine.page_size(&path, 0).unwrap();
    assert_eq!(clockwise.width, original.height);
    assert_eq!(clockwise.height, original.width);
    let rotated_glyph = engine.extract_text_positions(&path, 0).unwrap()[0].clone();
    let expected_x = original.height - (original_glyph.y + original_glyph.height);
    assert!((rotated_glyph.x - expected_x).abs() < 0.01);
    assert!((rotated_glyph.y - original_glyph.x).abs() < 0.01);
    assert!((rotated_glyph.width - original_glyph.height).abs() < 0.01);
    assert!((rotated_glyph.height - original_glyph.width).abs() < 0.01);

    studium_pdf::rotate_pdf_pages(&path, &[0], 90).unwrap();
    let upside_down = engine.page_size(&path, 0).unwrap();
    assert_eq!(upside_down.width, original.width);
    assert_eq!(upside_down.height, original.height);
    let upside_down_glyph = engine.extract_text_positions(&path, 0).unwrap()[0].clone();
    let expected_x = original.width - (original_glyph.x + original_glyph.width);
    let expected_y = original.height - (original_glyph.y + original_glyph.height);
    assert!((upside_down_glyph.x - expected_x).abs() < 0.01);
    assert!((upside_down_glyph.y - expected_y).abs() < 0.01);
    assert!((upside_down_glyph.width - original_glyph.width).abs() < 0.01);
    assert!((upside_down_glyph.height - original_glyph.height).abs() < 0.01);

    studium_pdf::rotate_pdf_pages(&path, &[0], 90).unwrap();
    let counterclockwise_glyph = engine.extract_text_positions(&path, 0).unwrap()[0].clone();
    let expected_x = original_glyph.y;
    let expected_y = original.width - (original_glyph.x + original_glyph.width);
    assert!((counterclockwise_glyph.x - expected_x).abs() < 0.01);
    assert!((counterclockwise_glyph.y - expected_y).abs() < 0.01);

    studium_pdf::rotate_pdf_pages(&path, &[0], 90).unwrap();
    let restored_glyph = engine.extract_text_positions(&path, 0).unwrap()[0].clone();
    assert!((restored_glyph.x - original_glyph.x).abs() < 0.01);
    assert!((restored_glyph.y - original_glyph.y).abs() < 0.01);
    assert!((restored_glyph.width - original_glyph.width).abs() < 0.01);
    assert!((restored_glyph.height - original_glyph.height).abs() < 0.01);

    assert!(
        engine
            .extract_text(&path, 0)
            .unwrap()
            .contains("Memory safety")
    );
    let _ = std::fs::remove_dir_all(&directory);
}

#[test]
fn invalid_rotation_requests_leave_the_pdf_unchanged() {
    let directory =
        std::env::temp_dir().join(format!("studium-rotate-invalid-{}", std::process::id()));
    std::fs::create_dir_all(&directory).unwrap();
    let path = directory.join("rotated.pdf");
    std::fs::copy(fixture(), &path).unwrap();
    let before = std::fs::read(&path).unwrap();

    assert!(matches!(
        studium_pdf::rotate_pdf_pages(&path, &[0], 45),
        Err(studium_pdf::PdfError::InvalidRotation { degrees: 45 })
    ));
    assert!(matches!(
        studium_pdf::rotate_pdf_pages(&path, &[], 90),
        Err(studium_pdf::PdfError::EmptyPageSelection)
    ));
    assert_eq!(std::fs::read(&path).unwrap(), before);
    let _ = std::fs::remove_dir_all(&directory);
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

fn sha256_hex(bytes: &[u8]) -> String {
    use sha2::{Digest, Sha256};
    let digest = Sha256::digest(bytes);
    digest.iter().map(|byte| format!("{byte:02x}")).collect()
}

fn assert_golden_render(
    engine: &mut PdfiumEngine,
    path: &Path,
    page: u32,
    width: u32,
    golden_name: &str,
) {
    let image = engine.render_page(path, page, width).unwrap();
    let digest = sha256_hex(&image.rgba);
    let golden_path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/golden")
        .join(format!("{golden_name}.sha256"));
    if std::env::var("STUDIUM_UPDATE_GOLDENS").is_ok() {
        std::fs::create_dir_all(golden_path.parent().unwrap()).unwrap();
        std::fs::write(&golden_path, format!("{digest}\n")).unwrap();
    }
    let expected = std::fs::read_to_string(&golden_path).unwrap_or_else(|_| {
        panic!("missing golden {golden_path:?}; regenerate with STUDIUM_UPDATE_GOLDENS=1")
    });
    assert_eq!(
        digest,
        expected.trim(),
        "rendered page diverged from committed golden; if this change is intentional regenerate with STUDIUM_UPDATE_GOLDENS=1"
    );
}

#[test]
fn rendered_pages_match_committed_goldens_when_engine_is_available() {
    let Some(mut engine) = engine_or_skip() else {
        eprintln!("skipping: PDFium is not available");
        return;
    };
    assert_golden_render(&mut engine, fixture(), 0, 512, "text-page0-512");
    assert_golden_render(&mut engine, fixture(), 0, 128, "text-page0-128");
    assert_golden_render(&mut engine, outline_fixture(), 0, 512, "outline-page0-512");
}

#[test]
fn encrypted_pdfs_unlock_through_the_password_registry() {
    let Some(mut engine) = engine_or_skip() else {
        eprintln!("skipping: PDFium is not available");
        return;
    };
    let copy =
        std::env::temp_dir().join(format!("studium-pdf-encrypted-{}.pdf", std::process::id()));
    std::fs::copy(fixture(), &copy).unwrap();
    // encrypt a copy of the fixture with a user password
    let mut document = lopdf::Document::load(&copy).unwrap();
    document.trailer.set(
        "ID",
        lopdf::Object::Array(vec![
            lopdf::Object::string_literal(b"STUDIUMTESTID01"),
            lopdf::Object::string_literal(b"STUDIUMTESTID01"),
        ]),
    );
    let version = lopdf::EncryptionVersion::V2 {
        document: &document,
        owner_password: "owner-secret",
        user_password: "user-secret",
        key_length: 128,
        permissions: lopdf::Permissions::all(),
    };
    #[allow(deprecated)]
    let state = lopdf::EncryptionState::try_from(version).unwrap();
    document.encrypt(&state).unwrap();
    let mut out = Vec::new();
    document.save_to(&mut out).unwrap();
    std::fs::write(&copy, out).unwrap();

    assert!(
        studium_pdf::pdf_needs_password(&copy),
        "encrypted file reports a password requirement"
    );
    assert!(
        engine.page_count(&copy).is_err(),
        "locked file refuses operations"
    );
    assert!(
        studium_pdf::set_pdf_password(&copy, "wrong-password").is_err(),
        "wrong passwords are rejected"
    );
    assert!(
        studium_pdf::pdf_needs_password(&copy),
        "still locked after a wrong try"
    );
    studium_pdf::set_pdf_password(&copy, "user-secret").unwrap();
    assert!(
        !studium_pdf::pdf_needs_password(&copy),
        "registered password unlocks transparently"
    );
    assert_eq!(engine.page_count(&copy).unwrap(), 1);
    let text = engine.extract_text(&copy, 0).unwrap();
    assert!(text.contains("Memory safety in systems research"));
    let _ = std::fs::remove_file(&copy);
}
