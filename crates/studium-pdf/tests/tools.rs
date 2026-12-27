use image::{DynamicImage, ImageFormat, Rgb, RgbImage};
use lopdf::{Dictionary, Document, Object, ObjectId, Stream, dictionary};
use std::io::Cursor;
use std::path::{Path, PathBuf};
use studium_pdf::tools::{
    self, Cancellation, CompressOptions, ImagePageFit, ImageToPdfOptions, MergeSource,
    PdfEncryption, SignaturePlacement, SplitMode, StampAnchor, WatermarkSpec,
};
use studium_pdf::{PdfEngine, PdfiumEngine, set_pdf_password};

struct TestDir {
    path: PathBuf,
}

impl TestDir {
    fn new(name: &str) -> Self {
        static NEXT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
        let path = std::env::temp_dir().join(format!(
            "studium-pdf-tools-{}-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed),
            name
        ));
        let _ = std::fs::remove_dir_all(&path);
        std::fs::create_dir_all(&path).unwrap();
        Self { path }
    }

    fn write(&self, name: &str, bytes: &[u8]) -> PathBuf {
        let path = self.path.join(name);
        std::fs::write(&path, bytes).unwrap();
        path
    }
}

impl Drop for TestDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.path);
    }
}

fn engine() -> Option<PdfiumEngine> {
    if PdfiumEngine::availability().is_err() {
        eprintln!("skipping PDFium-backed assertion; PDFium is not available");
        return None;
    }
    Some(PdfiumEngine)
}

fn rgb_png(width: u32, height: u32, pixel: impl Fn(u32, u32) -> Rgb<u8>) -> Vec<u8> {
    let image = RgbImage::from_fn(width, height, pixel);
    let mut cursor = Cursor::new(Vec::new());
    DynamicImage::ImageRgb8(image)
        .write_to(&mut cursor, ImageFormat::Png)
        .unwrap();
    cursor.into_inner()
}

fn rgba_png(width: u32, height: u32, pixel: impl Fn(u32, u32) -> [u8; 4]) -> Vec<u8> {
    let mut rgba = Vec::with_capacity((width * height * 4) as usize);
    for y in 0..height {
        for x in 0..width {
            rgba.extend_from_slice(&pixel(x, y));
        }
    }
    let image = image::RgbaImage::from_raw(width, height, rgba).unwrap();
    let mut cursor = Cursor::new(Vec::new());
    DynamicImage::ImageRgba8(image)
        .write_to(&mut cursor, ImageFormat::Png)
        .unwrap();
    cursor.into_inner()
}

fn jpeg_bytes(image: &RgbImage, quality: u8) -> Vec<u8> {
    let mut bytes = Vec::new();
    let mut encoder = image::codecs::jpeg::JpegEncoder::new_with_quality(&mut bytes, quality);
    encoder.encode_image(image).unwrap();
    bytes
}

fn with_jpeg_orientation(jpeg: &[u8], orientation: u16) -> Vec<u8> {
    let mut tiff = Vec::new();
    tiff.extend_from_slice(b"II");
    tiff.extend_from_slice(&42u16.to_le_bytes());
    tiff.extend_from_slice(&8u32.to_le_bytes());
    tiff.extend_from_slice(&1u16.to_le_bytes());
    tiff.extend_from_slice(&0x0112u16.to_le_bytes());
    tiff.extend_from_slice(&3u16.to_le_bytes());
    tiff.extend_from_slice(&1u32.to_le_bytes());
    tiff.extend_from_slice(&orientation.to_le_bytes());
    tiff.extend_from_slice(&[0, 0]);
    tiff.extend_from_slice(&0u32.to_le_bytes());
    let mut payload = b"Exif\0\0".to_vec();
    payload.extend_from_slice(&tiff);
    let mut app1 = vec![0xff, 0xe1];
    app1.extend_from_slice(&((payload.len() + 2) as u16).to_be_bytes());
    app1.extend_from_slice(&payload);
    let mut out = Vec::with_capacity(jpeg.len() + app1.len());
    out.extend_from_slice(&jpeg[..2]);
    out.extend_from_slice(&app1);
    out.extend_from_slice(&jpeg[2..]);
    out
}

struct PageSpec {
    text: String,
    width: f32,
    height: f32,
    rotate: i64,
    origin: (f32, f32),
}

impl PageSpec {
    fn text(text: &str) -> Self {
        Self {
            text: text.to_owned(),
            width: 612.0,
            height: 792.0,
            rotate: 0,
            origin: (0.0, 0.0),
        }
    }

    fn rotated(mut self, rotate: i64) -> Self {
        self.rotate = rotate;
        self
    }

    fn size(mut self, width: f32, height: f32) -> Self {
        self.width = width;
        self.height = height;
        self
    }

    fn origin(mut self, x: f32, y: f32) -> Self {
        self.origin = (x, y);
        self
    }
}

struct BuiltPdf {
    bytes: Vec<u8>,
    page_ids: Vec<ObjectId>,
}

fn build_pdf(specs: &[PageSpec]) -> BuiltPdf {
    let mut doc = Document::with_version("1.5");
    let pages_id = doc.new_object_id();
    let font_id = doc.add_object(dictionary! {
        "Type" => "Font",
        "Subtype" => "Type1",
        "BaseFont" => "Helvetica",
        "Encoding" => "WinAnsiEncoding",
    });
    let mut page_ids = Vec::new();
    for spec in specs {
        let content = format!(
            "BT /F1 20 Tf 72 700 Td ({}) Tj ET",
            spec.text.replace('(', "\\(").replace(')', "\\)")
        );
        let content_id = doc.add_object(Stream::new(Dictionary::new(), content.into_bytes()));
        let (ox, oy) = spec.origin;
        let page_id = doc.add_object(Object::Dictionary(dictionary! {
            "Type" => "Page",
            "Parent" => Object::Reference(pages_id),
            "MediaBox" => Object::Array(vec![
                Object::from(ox),
                Object::from(oy),
                Object::from(ox + spec.width),
                Object::from(oy + spec.height),
            ]),
            "Rotate" => Object::Integer(spec.rotate),
            "Resources" => Object::Dictionary(dictionary! {
                "Font" => Object::Dictionary(dictionary! { "F1" => Object::Reference(font_id) }),
            }),
            "Contents" => Object::Reference(content_id),
        }));
        page_ids.push(page_id);
    }
    let count = page_ids.len() as i64;
    doc.objects.insert(
        pages_id,
        Object::Dictionary(dictionary! {
            "Type" => "Pages",
            "Kids" => Object::Array(page_ids.iter().map(|id| Object::Reference(*id)).collect()),
            "Count" => Object::Integer(count),
        }),
    );
    let catalog_id = doc.add_object(Object::Dictionary(dictionary! {
        "Type" => "Catalog",
        "Pages" => Object::Reference(pages_id),
    }));
    doc.trailer.set("Root", Object::Reference(catalog_id));
    let mut bytes = Vec::new();
    doc.save_to(&mut bytes).unwrap();
    BuiltPdf { bytes, page_ids }
}

fn simple_pdf(texts: &[&str]) -> Vec<u8> {
    let specs: Vec<PageSpec> = texts.iter().map(|text| PageSpec::text(text)).collect();
    build_pdf(&specs).bytes
}

fn links_fixture() -> (Vec<u8>, Vec<ObjectId>) {
    let built = build_pdf(&[
        PageSpec::text("Alpha page one"),
        PageSpec::text("Beta page two").rotated(90),
        PageSpec::text("Gamma page three"),
    ]);
    let page_ids = built.page_ids.clone();
    let mut doc = Document::load_mem(&built.bytes).unwrap();
    let (p1, p2, p3) = (page_ids[0], page_ids[1], page_ids[2]);
    let link_to_two = doc.add_object(dictionary! {
        "Type" => "Annot",
        "Subtype" => "Link",
        "Rect" => Object::Array(vec![50.into(), 650.into(), 250.into(), 680.into()]),
        "Border" => Object::Array(vec![0.into(), 0.into(), 0.into()]),
        "Dest" => Object::Array(vec![Object::Reference(p2), "Fit".into()]),
    });
    let link_to_three = doc.add_object(dictionary! {
        "Type" => "Annot",
        "Subtype" => "Link",
        "Rect" => Object::Array(vec![50.into(), 600.into(), 250.into(), 630.into()]),
        "Border" => Object::Array(vec![0.into(), 0.into(), 0.into()]),
        "Dest" => Object::Array(vec![Object::Reference(p3), "Fit".into()]),
    });
    let named_dest = doc.add_object(dictionary! {
        "Type" => "Annot",
        "Subtype" => "Link",
        "Rect" => Object::Array(vec![50.into(), 550.into(), 250.into(), 580.into()]),
        "Border" => Object::Array(vec![0.into(), 0.into(), 0.into()]),
        "Dest" => Object::Name(b"chapter2".to_vec()),
    });
    let uri_link = doc.add_object(dictionary! {
        "Type" => "Annot",
        "Subtype" => "Link",
        "Rect" => Object::Array(vec![50.into(), 500.into(), 250.into(), 530.into()]),
        "Border" => Object::Array(vec![0.into(), 0.into(), 0.into()]),
        "A" => Object::Dictionary(dictionary! {
            "Type" => "Action",
            "S" => "URI",
            "URI" => Object::string_literal("https://example.org/paper"),
        }),
    });
    doc.get_dictionary_mut(p1).unwrap().set(
        "Annots",
        Object::Array(vec![
            Object::Reference(link_to_two),
            Object::Reference(link_to_three),
            Object::Reference(named_dest),
            Object::Reference(uri_link),
        ]),
    );
    let dest_value = Object::Array(vec![Object::Reference(p2), "Fit".into()]);
    let names_id = doc.add_object(dictionary! {
        "Dests" => Object::Dictionary(dictionary! {
            "Names" => Object::Array(vec![Object::string_literal("chapter2"), dest_value]),
        }),
    });
    doc.catalog_mut()
        .unwrap()
        .set("Names", Object::Reference(names_id));
    let mut bytes = Vec::new();
    doc.save_to(&mut bytes).unwrap();
    (bytes, page_ids)
}

fn form_fixture() -> Vec<u8> {
    let built = build_pdf(&[
        PageSpec::text("Form page one"),
        PageSpec::text("Form page two"),
    ]);
    let page_ids = built.page_ids.clone();
    let mut doc = Document::load_mem(&built.bytes).unwrap();
    let helv = doc.add_object(dictionary! {
        "Type" => "Font",
        "Subtype" => "Type1",
        "BaseFont" => "Helvetica",
    });
    let widget = doc.add_object(dictionary! {
        "Type" => "Annot",
        "Subtype" => "Widget",
        "FT" => "Tx",
        "T" => Object::string_literal("full_name"),
        "V" => Object::string_literal("Ada Lovelace"),
        "Rect" => Object::Array(vec![300.into(), 520.into(), 500.into(), 550.into()]),
        "F" => Object::Integer(4),
        "DA" => Object::string_literal("/Helv 12 Tf 0 g"),
        "P" => Object::Reference(page_ids[0]),
    });
    doc.get_dictionary_mut(page_ids[0])
        .unwrap()
        .set("Annots", Object::Array(vec![Object::Reference(widget)]));
    let acro = dictionary! {
        "Fields" => Object::Array(vec![Object::Reference(widget)]),
        "DA" => Object::string_literal("/Helv 12 Tf 0 g"),
        "DR" => Object::Dictionary(dictionary! {
            "Font" => Object::Dictionary(dictionary! {
                "Helv" => Object::Reference(helv),
            }),
        }),
    };
    doc.catalog_mut()
        .unwrap()
        .set("AcroForm", Object::Dictionary(acro));
    let mut bytes = Vec::new();
    doc.save_to(&mut bytes).unwrap();
    bytes
}

fn signed_fixture() -> Vec<u8> {
    let mut doc = Document::load_mem(&simple_pdf(&["Signed paper"])).unwrap();
    let field = doc.add_object(dictionary! {
        "FT" => "Sig",
        "T" => Object::string_literal("Approval"),
        "V" => Object::Dictionary(dictionary! {
            "Type" => "Sig",
            "Filter" => "Adobe.PPKLite",
            "ByteRange" => Object::Array(vec![0.into(), 100.into(), 200.into(), 300.into()]),
        }),
    });
    doc.catalog_mut().unwrap().set(
        "AcroForm",
        Object::Dictionary(dictionary! {
            "Fields" => Object::Array(vec![Object::Reference(field)]),
            "SigFlags" => Object::Integer(3),
        }),
    );
    let mut bytes = Vec::new();
    doc.save_to(&mut bytes).unwrap();
    bytes
}

fn link_targets(doc: &Document, page_index: u32) -> Vec<String> {
    let ids: Vec<ObjectId> = doc.get_pages().into_values().collect();
    let reverse: std::collections::HashMap<ObjectId, u32> = ids
        .iter()
        .enumerate()
        .map(|(index, id)| (*id, index as u32))
        .collect();
    let mut targets = Vec::new();
    let annots = doc
        .get_dictionary(ids[page_index as usize])
        .ok()
        .and_then(|page| page.get(b"Annots").ok().cloned());
    let Some(annots) = annots else {
        return targets;
    };
    let array = match annots {
        Object::Array(array) => array,
        Object::Reference(id) => doc
            .get_object(id)
            .ok()
            .and_then(|object| object.as_array().ok())
            .cloned()
            .unwrap_or_default(),
        _ => Vec::new(),
    };
    for annot in array {
        let dict = match &annot {
            Object::Reference(id) => doc
                .get_object(*id)
                .ok()
                .and_then(|object| object.as_dict().ok().cloned()),
            Object::Dictionary(dict) => Some(dict.clone()),
            _ => None,
        };
        let Some(dict) = dict else { continue };
        if dict.get(b"Subtype").and_then(Object::as_name).ok() != Some(b"Link".as_slice()) {
            continue;
        }
        if let Ok(dest) = dict.get(b"Dest") {
            if let Ok(array) = dest.as_array() {
                if let Ok(id) = array.first().unwrap().as_reference() {
                    if let Some(index) = reverse.get(&id) {
                        targets.push(format!("page:{index}"));
                    }
                }
            }
        } else if let Ok(action) = dict.get(b"A").and_then(|value| value.as_dict()) {
            if let Ok(kind) = action.get(b"S").and_then(Object::as_name) {
                if kind == b"URI" {
                    targets.push("uri".to_owned());
                } else if kind == b"GoTo" {
                    if let Ok(dest) = action.get(b"D").and_then(Object::as_array) {
                        if let Ok(id) = dest.first().unwrap().as_reference() {
                            if let Some(index) = reverse.get(&id) {
                                targets.push(format!("page:{index}"));
                            }
                        }
                    }
                }
            }
        }
    }
    targets
}

fn render(path: &Path, page: u32, width: u32) -> studium_pdf::PdfPageImage {
    let mut engine = PdfiumEngine;
    engine.render_page(path, page, width).expect("render page")
}

fn changed_bbox(
    before: &studium_pdf::PdfPageImage,
    after: &studium_pdf::PdfPageImage,
) -> Option<[u32; 4]> {
    assert_eq!(before.width, after.width);
    assert_eq!(before.height, after.height);
    let mut min_x = u32::MAX;
    let mut min_y = u32::MAX;
    let mut max_x = 0;
    let mut max_y = 0;
    let mut changed = false;
    for y in 0..before.height {
        for x in 0..before.width {
            let index = ((y * before.width + x) * 4) as usize;
            if before.rgba[index..index + 4] != after.rgba[index..index + 4] {
                changed = true;
                min_x = min_x.min(x);
                min_y = min_y.min(y);
                max_x = max_x.max(x);
                max_y = max_y.max(y);
            }
        }
    }
    changed.then_some([min_x, min_y, max_x, max_y])
}

#[test]
fn inspect_reports_pages_and_blocks_encrypted_and_signed_documents() {
    let dir = TestDir::new("inspect");
    let pdf = dir.write("sample.pdf", &simple_pdf(&["One", "Two", "Three"]));
    let inspection = tools::inspect_pdf(&pdf).unwrap();
    assert_eq!(inspection.page_count, 3);
    assert!(!inspection.encrypted);
    assert!(!inspection.signed);
    assert_eq!(inspection.pages.len(), 3);
    assert_eq!(inspection.pages[0].width_pt, 612.0);
    assert_eq!(inspection.pages[0].height_pt, 792.0);
    assert!(inspection.blocking_error().is_none());

    let rotated = dir.write(
        "rotated.pdf",
        &build_pdf(&[PageSpec::text("Turned").rotated(90)]).bytes,
    );
    let inspection = tools::inspect_pdf(&rotated).unwrap();
    assert_eq!(inspection.pages[0].rotation, 90);
    assert_eq!(inspection.pages[0].display_size(), (792.0, 612.0));

    let signed = dir.write("signed.pdf", &signed_fixture());
    let inspection = tools::inspect_pdf(&signed).unwrap();
    assert!(inspection.signed);
    assert_eq!(
        inspection.blocking_error(),
        Some(tools::PdfToolError::Signed)
    );
    let cancel = Cancellation::new();
    assert_eq!(
        tools::extract_pages(&signed, &[0], &cancel).unwrap_err(),
        tools::PdfToolError::Signed
    );
    assert_eq!(
        tools::compress_pdf(&signed, &CompressOptions::default(), &cancel).unwrap_err(),
        tools::PdfToolError::Signed
    );
    assert_eq!(
        tools::protect_pdf(&signed, "secret", PdfEncryption::Aes256, &cancel).unwrap_err(),
        tools::PdfToolError::Signed
    );

    let protected =
        tools::protect_pdf(&pdf, "open sesame", PdfEncryption::Aes256, &cancel).unwrap();
    let protected_path = dir.write("protected.pdf", &protected);
    let inspection = tools::inspect_pdf(&protected_path).unwrap();
    assert!(inspection.encrypted);
    assert_eq!(
        inspection.blocking_error(),
        Some(tools::PdfToolError::Encrypted)
    );
    assert_eq!(
        tools::reorder_pages(&protected_path, &[0, 1, 2], &cancel).unwrap_err(),
        tools::PdfToolError::Encrypted
    );
    assert_eq!(
        tools::merge_pdfs(
            &[MergeSource {
                path: protected_path.clone(),
                pages: None
            }],
            &cancel
        )
        .unwrap_err(),
        tools::PdfToolError::Encrypted
    );
    let original = std::fs::read(&pdf).unwrap();
    assert_eq!(
        std::fs::read(&pdf).unwrap(),
        original,
        "inspection never writes"
    );
}

#[test]
fn stage_page_surgery_preserves_rendering_rotation_and_surviving_links() {
    let Some(_) = engine() else { return };
    let dir = TestDir::new("surgery");
    let (bytes, _) = links_fixture();
    let source = dir.write("source.pdf", &bytes);
    let original_bytes = bytes.clone();
    let cancel = Cancellation::new();
    let before_second = render(&source, 1, 256);

    // Extract pages 1 and 3: page 1's links to removed page 2 go; link to
    // page 3 and the URI link stay.
    let extracted = tools::extract_pages(&source, &[0, 2], &cancel).unwrap();
    let extracted_path = dir.write("extracted.pdf", &extracted);
    let mut engine = PdfiumEngine;
    assert_eq!(engine.page_count(&extracted_path).unwrap(), 2);
    assert!(
        engine
            .extract_text(&extracted_path, 0)
            .unwrap()
            .contains("Alpha page one")
    );
    assert!(
        engine
            .extract_text(&extracted_path, 1)
            .unwrap()
            .contains("Gamma page three")
    );
    let extracted_doc = Document::load(&extracted_path).unwrap();
    let targets = link_targets(&extracted_doc, 0);
    assert_eq!(
        targets,
        vec!["page:1", "uri"],
        "catalog named destination rewritten to the surviving page: {targets:?}"
    );
    assert!(
        extracted_doc.catalog().unwrap().get(b"Names").is_err(),
        "named destination tree is dropped with the removed page"
    );

    // Delete page 1: page 2 still renders identically and keeps its rotation.
    let deleted = tools::delete_pages(&source, &[0], &cancel).unwrap();
    let deleted_path = dir.write("deleted.pdf", &deleted);
    assert_eq!(engine.page_count(&deleted_path).unwrap(), 2);
    let after_second = render(&deleted_path, 0, 256);
    assert_eq!(
        before_second.rgba, after_second.rgba,
        "kept rotated page renders identically"
    );
    assert_eq!(
        tools::inspect_pdf(&deleted_path).unwrap().pages[0].rotation,
        90
    );
    assert_eq!(
        link_targets(&Document::load(&deleted_path).unwrap(), 0),
        Vec::<String>::new()
    );
    assert_eq!(
        tools::inspect_pdf(&deleted_path).unwrap().pages[0].display_size(),
        (792.0, 612.0)
    );

    // Reorder: page 3 first, then page 1 and 2.
    let before_third = render(&source, 2, 256);
    let reordered = tools::reorder_pages(&source, &[2, 0, 1], &cancel).unwrap();
    let reordered_path = dir.write("reordered.pdf", &reordered);
    assert_eq!(engine.page_count(&reordered_path).unwrap(), 3);
    assert_eq!(render(&reordered_path, 0, 256).rgba, before_third.rgba);
    let reordered_doc = Document::load(&reordered_path).unwrap();
    // Page 1 moved to index 1; its links to original pages 2 and 3 now point
    // to indices 2 and 0 respectively.
    assert_eq!(
        link_targets(&reordered_doc, 1),
        vec!["page:2", "page:0", "page:2", "uri"]
    );
    assert_eq!(
        tools::reorder_pages(&source, &[0, 0, 1], &cancel).unwrap_err(),
        tools::PdfToolError::DuplicatePage { page: 0 }
    );
    assert_eq!(
        tools::reorder_pages(&source, &[0, 1], &cancel).unwrap_err(),
        tools::PdfToolError::ReorderNotPermutation
    );
    assert_eq!(
        tools::extract_pages(&source, &[0, 0], &cancel).unwrap_err(),
        tools::PdfToolError::DuplicatePage { page: 0 }
    );
    assert_eq!(
        tools::extract_pages(&source, &[3], &cancel).unwrap_err(),
        tools::PdfToolError::PageOutOfRange {
            page: 3,
            page_count: 3
        }
    );
    assert_eq!(
        tools::delete_pages(&source, &[0, 1, 2], &cancel).unwrap_err(),
        tools::PdfToolError::InvalidRange(
            "Deleting every page would leave nothing; keep at least one page".to_owned()
        )
    );
    assert_eq!(
        std::fs::read(&source).unwrap(),
        original_bytes,
        "source stays untouched"
    );
}

#[test]
fn split_ranges_and_merge_keep_order_content_and_internal_links() {
    let Some(_) = engine() else { return };
    let dir = TestDir::new("splitmerge");
    let (bytes, _) = links_fixture();
    let source = dir.write("source.pdf", &bytes);
    let cancel = Cancellation::new();

    let parts = tools::split_pdf(&source, &SplitMode::EveryPage, &cancel).unwrap();
    assert_eq!(parts.len(), 3);
    assert_eq!(parts[0].name_suffix, "page-1");
    assert_eq!(parts[1].name_suffix, "page-2");
    assert_eq!(parts[1].label, "Page 2");
    let mut engine = PdfiumEngine;
    for (index, part) in parts.iter().enumerate() {
        let path = dir.write(&format!("part-{index}.pdf"), &part.bytes);
        assert_eq!(engine.page_count(&path).unwrap(), 1);
        assert_eq!(part.page_count, 1);
    }

    let ranges = tools::parse_page_ranges("1-2, 3", 3).unwrap();
    assert_eq!(ranges.len(), 2);
    assert_eq!(ranges[0].label(), "Pages 1-2");
    assert_eq!(ranges[0].name_suffix(), "pages-1-2");
    assert_eq!(ranges[1].name_suffix(), "page-3");
    let ranged_parts = tools::split_pdf(&source, &SplitMode::Ranges(ranges), &cancel).unwrap();
    assert_eq!(ranged_parts.len(), 2);
    let range_path = dir.write("range-1-2.pdf", &ranged_parts[0].bytes);
    assert_eq!(engine.page_count(&range_path).unwrap(), 2);
    assert!(
        engine
            .extract_text(&range_path, 0)
            .unwrap()
            .contains("Alpha page one")
    );
    assert_eq!(
        render(&range_path, 1, 200).rgba,
        render(&source, 1, 200).rgba,
        "the rotated second page stays pixel-identical in the range copy"
    );
    let ranged_doc = Document::load(&range_path).unwrap();
    assert_eq!(
        link_targets(&ranged_doc, 0),
        vec!["page:1", "page:1", "uri"]
    );

    for (bad, expected) in [
        ("", "1-3"),
        ("0", "numbered from 1"),
        ("3-1", "backwards"),
        ("1-4", "past this 3-page"),
        ("one", "not a page number"),
    ] {
        let error = tools::parse_page_ranges(bad, 3).unwrap_err().to_string();
        assert!(error.contains(expected), "{bad:?} -> {error}");
    }
    assert!(tools::parse_page_ranges("1-4", 3).is_err());
    assert!(tools::split_pdf(&source, &SplitMode::Ranges(vec![]), &cancel).is_err());

    // Merge parts out of order with a page range, then verify page order and
    // that the internal link from source page 1 to source page 2 survives
    // within the merged document after cloning.
    let merged = tools::merge_pdfs(
        &[
            MergeSource {
                path: source.clone(),
                pages: Some(vec![2, 0]),
            },
            MergeSource {
                path: dir.path.join("part-1.pdf"),
                pages: None,
            },
        ],
        &cancel,
    )
    .unwrap();
    let merged_path = dir.write("merged.pdf", &merged);
    assert_eq!(engine.page_count(&merged_path).unwrap(), 3);
    assert!(
        engine
            .extract_text(&merged_path, 0)
            .unwrap()
            .contains("Gamma page three")
    );
    assert!(
        engine
            .extract_text(&merged_path, 1)
            .unwrap()
            .contains("Alpha page one")
    );
    assert_eq!(engine.page_size(&merged_path, 2).unwrap().width, 792.0);
    let merged_doc = Document::load(&merged_path).unwrap();
    // Original page 1 is at merged index 1; its links to original page 2
    // (removed by the range) and page 3 (now index 0) are rewritten/dropped.
    assert_eq!(link_targets(&merged_doc, 1), vec!["page:0", "uri"]);
    let before_beta = render(&dir.path.join("part-1.pdf"), 0, 256);
    assert_eq!(render(&merged_path, 2, 256).rgba, before_beta.rgba);

    assert_eq!(
        tools::merge_pdfs(&[], &cancel).unwrap_err(),
        tools::PdfToolError::EmptyInput
    );
    assert_eq!(
        tools::merge_pdfs(
            &[MergeSource {
                path: source.clone(),
                pages: Some(vec![9]),
            }],
            &cancel
        )
        .unwrap_err(),
        tools::PdfToolError::PageOutOfRange {
            page: 9,
            page_count: 3
        }
    );
}

#[test]
fn forms_are_preserved_for_whole_document_copies_and_flagged_by_inspection() {
    let Some(_) = engine() else { return };
    let dir = TestDir::new("forms");
    let source = dir.write("form.pdf", &form_fixture());
    let inspection = tools::inspect_pdf(&source).unwrap();
    assert!(inspection.has_forms);
    assert!(!inspection.has_xfa_form);
    let cancel = Cancellation::new();

    let stamped = tools::add_watermark(
        &source,
        &[0, 1],
        &WatermarkSpec {
            text: "REVIEW".to_owned(),
            ..WatermarkSpec::default()
        },
        &cancel,
    )
    .unwrap();
    let stamped_path = dir.write("stamped.pdf", &stamped);
    let doc = Document::load(&stamped_path).unwrap();
    let form = doc
        .catalog()
        .unwrap()
        .get(b"AcroForm")
        .and_then(|object| match object {
            Object::Reference(id) => doc.get_object(*id),
            other => Ok(other),
        })
        .unwrap()
        .as_dict()
        .unwrap();
    let fields = form.get(b"Fields").unwrap().as_array().unwrap();
    let widget = doc
        .get_object(fields[0].as_reference().unwrap())
        .unwrap()
        .as_dict()
        .unwrap();
    assert_eq!(
        widget.get(b"V").unwrap().as_str().unwrap(),
        b"Ada Lovelace",
        "form field value survives a whole-document copy"
    );
    let mut engine = PdfiumEngine;
    assert!(
        engine
            .extract_text(&stamped_path, 0)
            .unwrap()
            .contains("REVIEW")
    );
    assert!(
        engine
            .extract_text(&stamped_path, 0)
            .unwrap()
            .contains("Form page one")
    );

    let compressed = tools::compress_pdf(&source, &CompressOptions::default(), &cancel).unwrap();
    let compressed_path = dir.write("compressed.pdf", &compressed.bytes);
    let doc = Document::load(&compressed_path).unwrap();
    assert!(doc.catalog().unwrap().has(b"AcroForm"));
    assert!(
        Document::load(&source)
            .unwrap()
            .catalog()
            .unwrap()
            .has(b"AcroForm")
    );
}

#[test]
fn compress_reduces_losslessly_and_downscales_large_images_when_asked() {
    let Some(_) = engine() else { return };
    let dir = TestDir::new("compress");
    let cancel = Cancellation::new();

    // A plain text PDF saved uncompressed shrinks substantially without any
    // visual change.
    let text_source = dir.write("text.pdf", &simple_pdf(&["One", "Two", "Three"]));
    let before_text = render(&text_source, 0, 240);
    let compressed =
        tools::compress_pdf(&text_source, &CompressOptions::default(), &cancel).unwrap();
    assert!(
        compressed.smaller,
        "{} -> {}",
        compressed.original_bytes,
        compressed.bytes.len()
    );
    assert!(compressed.bytes.len() < compressed.original_bytes);
    let compressed_path = dir.write("text-compressed.pdf", &compressed.bytes);
    let mut engine = PdfiumEngine;
    assert_eq!(engine.page_count(&compressed_path).unwrap(), 3);
    assert!(
        engine
            .extract_text(&compressed_path, 0)
            .unwrap()
            .contains("One")
    );
    assert_eq!(
        render(&compressed_path, 0, 240).rgba,
        before_text.rgba,
        "lossless compression keeps rendered pixels identical"
    );

    // A big image PDF shrinks further with image downsampling, while the page
    // geometry and overall picture stay intact.
    let big = RgbImage::from_fn(2200, 1500, |x, y| {
        Rgb([
            ((x * 255) / 2200) as u8,
            ((y * 255) / 1500) as u8,
            if (x / 80 + y / 80) % 2 == 0 { 200 } else { 70 },
        ])
    });
    let jpeg = jpeg_bytes(&big, 92);
    let pdf_bytes = tools::images_to_pdf(
        &[jpeg],
        &ImageToPdfOptions {
            fit: ImagePageFit::ImageSize,
            dpi: 150.0,
            margin_pt: 0.0,
        },
        &cancel,
    )
    .unwrap();
    let image_source = dir.write("image.pdf", &pdf_bytes);
    let before_image = render(&image_source, 0, 240);
    let options = CompressOptions {
        reduce_images: true,
        max_image_edge: 900,
        jpeg_quality: 78,
    };
    let compressed = tools::compress_pdf(&image_source, &options, &cancel).unwrap();
    assert!(compressed.smaller);
    assert_eq!(compressed.recompressed_images, 1);
    assert!(compressed.bytes.len() < pdf_bytes.len());
    let compressed_path = dir.write("image-compressed.pdf", &compressed.bytes);
    let after_image = render(&compressed_path, 0, 240);
    assert_eq!(
        (before_image.width, before_image.height),
        (after_image.width, after_image.height),
        "page geometry is unchanged"
    );
    let diff: f64 = before_image
        .rgba
        .chunks_exact(4)
        .zip(after_image.rgba.chunks_exact(4))
        .map(|(a, b)| {
            (0..3)
                .map(|index| (a[index] as f64 - b[index] as f64).abs())
                .sum::<f64>()
                / 3.0
        })
        .sum::<f64>()
        / (before_image.width as f64 * before_image.height as f64);
    assert!(
        diff < 12.0,
        "downsampled image remains visually close (mean diff {diff})"
    );

    // Compressing an already optimised copy does not claim a reduction.
    let again =
        tools::compress_pdf(&compressed_path, &CompressOptions::default(), &cancel).unwrap();
    assert!(
        !again.smaller || again.bytes.len() < pdf_bytes.len(),
        "candidate is never reported smaller than its input unless it is"
    );
    assert_eq!(again.smaller, again.bytes.len() < compressed.bytes.len());
    assert!(
        tools::compress_pdf(
            &image_source,
            &CompressOptions {
                reduce_images: true,
                max_image_edge: 10,
                jpeg_quality: 200,
            },
            &cancel
        )
        .is_err()
    );
}

#[test]
fn images_to_pdf_handles_formats_alpha_orientation_and_page_fits() {
    let Some(_) = engine() else { return };
    let dir = TestDir::new("images");
    let cancel = Cancellation::new();
    let png = rgb_png(400, 200, |x, _| {
        if x < 200 {
            Rgb([220, 30, 30])
        } else {
            Rgb([30, 60, 220])
        }
    });
    let transparent = rgba_png(120, 120, |x, y| {
        if (40..80).contains(&x) && (40..80).contains(&y) {
            [0, 0, 0, 255]
        } else {
            [255, 255, 255, 0]
        }
    });
    let jpeg = jpeg_bytes(
        &RgbImage::from_fn(120, 60, |x, _| Rgb([(x * 2) as u8, 180, 40])),
        90,
    );
    let options = ImageToPdfOptions {
        fit: ImagePageFit::ImageSize,
        dpi: 72.0,
        margin_pt: 0.0,
    };
    let pdf = tools::images_to_pdf(
        &[png.clone(), transparent.clone(), jpeg.clone()],
        &options,
        &cancel,
    )
    .unwrap();
    let path = dir.write("images.pdf", &pdf);
    let mut engine = PdfiumEngine;
    assert_eq!(engine.page_count(&path).unwrap(), 3);
    let first = engine.page_size(&path, 0).unwrap();
    assert!((first.width - 400.0).abs() < 0.5, "{first:?}");
    assert!((first.height - 200.0).abs() < 0.5, "{first:?}");
    let rendered = render(&path, 0, 200);
    let left =
        &rendered.rgba[(rendered.width as usize * (rendered.height as usize / 2) + 20) * 4..];
    assert!(
        left[0] > 180 && left[2] < 80,
        "left half stays red: {:?}",
        &left[..3]
    );
    let right_start =
        (rendered.width as usize * (rendered.height as usize / 2) + rendered.width as usize - 20)
            * 4;
    let right = &rendered.rgba[right_start..];
    assert!(
        right[2] > 180 && right[0] < 80,
        "right half stays blue: {:?}",
        &right[..3]
    );
    let mask_page = render(&path, 1, 120);
    let center_index =
        ((mask_page.height / 2 * mask_page.width + mask_page.width / 2) * 4) as usize;
    assert!(
        mask_page.rgba[center_index] < 40,
        "opaque center of transparent PNG draws"
    );
    let corner_index = ((2 * mask_page.width + 2) * 4) as usize;
    assert!(
        mask_page.rgba[corner_index] > 230,
        "transparent PNG area shows the page white: {:?}",
        &mask_page.rgba[corner_index..corner_index + 3]
    );

    let a4 = tools::images_to_pdf(
        &[png.clone()],
        &ImageToPdfOptions {
            fit: ImagePageFit::A4,
            dpi: 150.0,
            margin_pt: 24.0,
        },
        &cancel,
    )
    .unwrap();
    let a4_path = dir.write("a4.pdf", &a4);
    let landscape = engine.page_size(&a4_path, 0).unwrap();
    assert!((landscape.width - 841.89).abs() < 0.5, "{landscape:?}");
    assert!((landscape.height - 595.28).abs() < 0.5, "{landscape:?}");

    // EXIF orientation rotates a landscape JPEG into a portrait page.
    let oriented = with_jpeg_orientation(&jpeg, 6);
    let pdf = tools::images_to_pdf(
        &[oriented],
        &ImageToPdfOptions {
            fit: ImagePageFit::ImageSize,
            dpi: 72.0,
            margin_pt: 0.0,
        },
        &cancel,
    )
    .unwrap();
    let oriented_path = dir.write("oriented.pdf", &pdf);
    let size = engine.page_size(&oriented_path, 0).unwrap();
    assert!(
        (size.width - 60.0).abs() < 0.5,
        "EXIF rotation swaps the page: {size:?}"
    );
    assert!(
        (size.height - 120.0).abs() < 0.5,
        "EXIF rotation swaps the page: {size:?}"
    );

    assert_eq!(
        tools::images_to_pdf(&[], &options, &cancel).unwrap_err(),
        tools::PdfToolError::EmptyInput
    );
    assert_eq!(
        tools::images_to_pdf(&[b"not an image".to_vec()], &options, &cancel).unwrap_err(),
        tools::PdfToolError::InvalidImage("This file is not a supported image".to_owned())
    );
}

#[test]
fn watermark_centers_on_every_rotation_and_page_selection() {
    let Some(_) = engine() else { return };
    let dir = TestDir::new("watermark");
    let built = build_pdf(&[
        PageSpec::text("Plain page").size(612.0, 792.0),
        PageSpec::text("Quarter turn").rotated(90),
        PageSpec::text("Half turn").rotated(180),
        PageSpec::text("Three quarters").rotated(270),
        PageSpec::text("Offset crop")
            .origin(100.0, 50.0)
            .size(500.0, 700.0),
    ]);
    let source = dir.write("source.pdf", &built.bytes);
    let cancel = Cancellation::new();
    let spec = WatermarkSpec {
        text: "CONFIDENTIAL".to_owned(),
        size_pt: 40.0,
        opacity: 0.35,
        angle_deg: 45.0,
        color: [0.75, 0.1, 0.12],
    };
    let stamped = tools::add_watermark(&source, &[0, 1, 2, 3, 4], &spec, &cancel).unwrap();
    let stamped_path = dir.write("stamped.pdf", &stamped);
    let mut engine = PdfiumEngine;
    assert_eq!(engine.page_count(&stamped_path).unwrap(), 5);
    for page in 0..5u32 {
        let before = render(&source, page, 260);
        let after = render(&stamped_path, page, 260);
        let text = engine.extract_text(&stamped_path, page).unwrap();
        assert!(
            text.contains("CONFIDENTIAL"),
            "page {page} keeps watermark text: {text:?}"
        );
        let bbox = changed_bbox(&before, &after).unwrap_or_else(|| panic!("page {page} changed"));
        let center_x = (bbox[0] + bbox[2]) as f32 / 2.0 / before.width as f32;
        let center_y = (bbox[1] + bbox[3]) as f32 / 2.0 / before.height as f32;
        assert!(
            (center_x - 0.5).abs() < 0.16 && (center_y - 0.5).abs() < 0.16,
            "page {page} watermark sits near the visible center ({center_x:.2}, {center_y:.2}), bbox {bbox:?}"
        );
        let width = (bbox[2] - bbox[0]) as f32 / before.width as f32;
        assert!(
            width > 0.2,
            "watermark is visible on page {page} ({width:.2})"
        );
    }
    let original_text = engine.extract_text(&source, 0).unwrap();
    assert!(
        engine
            .extract_text(&stamped_path, 0)
            .unwrap()
            .contains("Plain page")
    );
    assert!(original_text.contains("Plain page"));

    // Unselected pages stay pixel-identical.
    let subset = tools::add_watermark(&source, &[1], &spec, &cancel).unwrap();
    let subset_path = dir.write("subset.pdf", &subset);
    assert_eq!(
        render(&source, 0, 200).rgba,
        render(&subset_path, 0, 200).rgba
    );
    assert_ne!(
        render(&source, 1, 200).rgba,
        render(&subset_path, 1, 200).rgba
    );
    assert_eq!(std::fs::read(&source).unwrap(), built.bytes);

    let invalid = [
        WatermarkSpec {
            text: "  ".into(),
            ..spec.clone()
        },
        WatermarkSpec {
            text: "नमस्ते".into(),
            ..spec.clone()
        },
        WatermarkSpec {
            size_pt: 2.0,
            ..spec.clone()
        },
        WatermarkSpec {
            opacity: 1.5,
            ..spec.clone()
        },
        WatermarkSpec {
            angle_deg: 120.0,
            ..spec.clone()
        },
    ];
    for spec in invalid {
        assert!(tools::add_watermark(&source, &[0], &spec, &cancel).is_err());
    }
    assert!(tools::add_watermark(&source, &[], &spec, &cancel).is_err());
    assert!(tools::add_watermark(&source, &[8], &spec, &cancel).is_err());
}

#[test]
fn signature_image_lands_in_the_planned_rectangle_for_each_anchor_and_rotation() {
    let Some(_) = engine() else { return };
    let dir = TestDir::new("signature-image");
    let signature = rgba_png(240, 80, |x, y| {
        let on_stroke = (y as i32 - 40).abs() < 8 || ((x as i32 * 3 + y as i32 * 2) % 97) < 6;
        if on_stroke {
            [12, 24, 120, 255]
        } else {
            [0, 0, 0, 0]
        }
    });
    let built = build_pdf(&[
        PageSpec::text("Sign me"),
        PageSpec::text("Turned").rotated(90),
        PageSpec::text("Upside down").rotated(180),
        PageSpec::text("Quarter").rotated(270),
    ]);
    let source = dir.write("source.pdf", &built.bytes);
    let cancel = Cancellation::new();
    let inspection = tools::inspect_pdf(&source).unwrap();
    let image_path = dir.write("signature.png", &signature);

    let cases = [
        (0u32, StampAnchor::BottomRight, 300u32),
        (0, StampAnchor::TopLeft, 300),
        (0, StampAnchor::Center, 300),
        (1, StampAnchor::BottomRight, 260),
        (2, StampAnchor::BottomLeft, 260),
        (3, StampAnchor::TopRight, 260),
    ];
    for (page, anchor, render_width) in cases {
        let placement = SignaturePlacement {
            anchor,
            width_fraction: 0.3,
        };
        let stamped = tools::stamp_signature_image(
            &source,
            &[page],
            &std::fs::read(&image_path).unwrap(),
            false,
            placement,
            &cancel,
        )
        .unwrap();
        let stamped_path = dir.write(&format!("stamped-{page}-{anchor:?}.pdf"), &stamped);
        assert_eq!(tools::inspect_pdf(&stamped_path).unwrap().page_count, 4);
        assert!(!tools::inspect_pdf(&stamped_path).unwrap().signed);
        let preview_page = (page + 1) % 4;
        assert_eq!(
            render(&source, preview_page, 220).rgba,
            render(&stamped_path, preview_page, 220).rgba,
            "other pages stay identical"
        );
        let before = render(&source, page, render_width);
        let after = render(&stamped_path, page, render_width);
        let bbox =
            changed_bbox(&before, &after).unwrap_or_else(|| panic!("stamp changed page {page}"));
        let info = inspection.page_info(page).unwrap();
        let rect = info.stamp_rect(anchor, 0.3, 3.0);
        let (display_w, display_h) = info.display_size();
        let scale_x = after.width as f32 / display_w;
        let scale_y = after.height as f32 / display_h;
        let expected = [
            rect.x * scale_x,
            rect.y * scale_y,
            (rect.x + rect.width) * scale_x,
            (rect.y + rect.height) * scale_y,
        ];
        assert!(
            bbox[0] as f32 >= expected[0] - 5.0
                && bbox[1] as f32 >= expected[1] - 5.0
                && bbox[2] as f32 <= expected[2] + 5.0
                && bbox[3] as f32 <= expected[3] + 5.0,
            "page {page} {anchor:?}: stamp bbox {bbox:?} should sit inside planned rect {expected:?}"
        );
        assert!(
            (bbox[2] - bbox[0]) as f32 > expected[2] - expected[0] - 12.0,
            "stamp fills the planned width"
        );
    }

    // Near-white backgrounds can be dropped to transparency.
    let scan = rgba_png(120, 60, |x, y| {
        if y > 25 && y < 35 && x > 10 && x < 110 {
            [20, 20, 20, 255]
        } else {
            [255, 255, 255, 255]
        }
    });
    let decoded = tools::decode_signature_image(&scan, false, 2000).unwrap();
    assert_eq!(decoded.rgba[3], 255);
    let cleaned = tools::decode_signature_image(&scan, true, 2000).unwrap();
    assert_eq!(cleaned.rgba[3], 0);
    let blank = rgba_png(20, 20, |_, _| [255, 255, 255, 255]);
    assert_eq!(
        tools::stamp_signature_image(
            &source,
            &[0],
            &blank,
            true,
            SignaturePlacement::default(),
            &cancel
        )
        .unwrap_err(),
        tools::PdfToolError::InvalidSignature(
            "The signature image is blank after removing the white background".to_owned()
        )
    );
    assert_eq!(std::fs::read(&source).unwrap(), built.bytes);
}

#[test]
fn drawn_signature_is_normalized_and_stamped_as_vector_ink() {
    let Some(_) = engine() else { return };
    let dir = TestDir::new("signature-ink");
    let built = build_pdf(&[PageSpec::text("Agreement"), PageSpec::text("Second")]);
    let source = dir.write("source.pdf", &built.bytes);
    let cancel = Cancellation::new();
    let pad_aspect = 3.0;
    let raw = vec![
        vec![
            [0.1, 0.7],
            [0.2, 0.3],
            [0.3, 0.75],
            [0.42, 0.35],
            [0.55, 0.7],
            [0.7, 0.4],
            [0.9, 0.55],
        ],
        vec![[0.2, 0.25], [0.8, 0.3]],
    ];
    let ink = tools::normalize_ink_strokes(&raw, pad_aspect);
    assert_eq!(ink.paths.len(), 2);
    assert!(
        ink.aspect > 1.0,
        "trimmed ink box keeps the wide pad aspect: {}",
        ink.aspect
    );
    assert!(
        ink.paths
            .iter()
            .flatten()
            .all(|point| point[0] >= 0.0 && point[0] <= 1.0 && point[1] >= 0.0 && point[1] <= 1.0)
    );
    let empty = tools::normalize_ink_strokes(&[], pad_aspect);
    assert!(empty.paths.is_empty());

    let placement = SignaturePlacement {
        anchor: StampAnchor::BottomCenter,
        width_fraction: 0.32,
    };
    let stamped = tools::stamp_signature_ink(
        &source,
        &[0, 1],
        &ink,
        [0.05, 0.12, 0.5],
        placement,
        &cancel,
    )
    .unwrap();
    let stamped_path = dir.write("ink.pdf", &stamped);
    let inspection = tools::inspect_pdf(&stamped_path).unwrap();
    assert!(
        !inspection.signed,
        "visual ink is not a cryptographic signature"
    );
    for page in 0..2u32 {
        let before = render(&source, page, 300);
        let after = render(&stamped_path, page, 300);
        let bbox =
            changed_bbox(&before, &after).unwrap_or_else(|| panic!("ink changed page {page}"));
        let info = inspection.page_info(page).unwrap();
        let rect = info.stamp_rect(placement.anchor, placement.width_fraction, ink.aspect);
        let scale = after.width as f32 / info.display_size().0;
        assert!(
            bbox[0] as f32 >= rect.x * scale - 6.0
                && bbox[2] as f32 <= (rect.x + rect.width) * scale + 6.0,
            "ink stays inside its box"
        );
        let mut blue_pixels = 0;
        for pixel in after.rgba.chunks_exact(4) {
            if pixel[2] as i32 > pixel[0] as i32 + 30 && pixel[2] > 60 {
                blue_pixels += 1;
            }
        }
        assert!(
            blue_pixels > 20,
            "ink color is visible on page {page} ({blue_pixels})"
        );
    }
    assert_eq!(
        tools::stamp_signature_ink(&source, &[0], &empty, [0.0, 0.0, 0.0], placement, &cancel)
            .unwrap_err(),
        tools::PdfToolError::InvalidSignature(
            "Draw a signature before placing it on the PDF".to_owned()
        )
    );
    assert!(
        tools::stamp_signature_ink(&source, &[0, 0], &ink, [0.0, 0.0, 0.0], placement, &cancel)
            .is_err()
    );
}

#[test]
fn password_protection_uses_library_encryption_without_storing_the_password() {
    let Some(_) = engine() else { return };
    let dir = TestDir::new("password");
    let source = dir.write("source.pdf", &simple_pdf(&["Secret page", "Second secret"]));
    let cancel = Cancellation::new();
    let password = "café-pass-123!";
    for (encryption, expected_major) in [
        (PdfEncryption::Aes256, "2.0"),
        (PdfEncryption::Aes128, "1.7"),
    ] {
        let output = tools::protect_pdf(&source, password, encryption, &cancel).unwrap();
        assert!(output.starts_with(b"%PDF-"));
        let header = String::from_utf8_lossy(
            &output[..output.iter().position(|b| *b == b'\n').unwrap_or(8)],
        );
        assert!(header.contains(expected_major), "{header}");
        assert!(
            output
                .windows(password.len())
                .all(|window| window != password.as_bytes()),
            "password bytes must never appear in the encrypted file"
        );
        let path = dir.write(&format!("protected-{expected_major}.pdf"), &output);
        let inspection = tools::inspect_pdf(&path).unwrap();
        assert!(inspection.encrypted);
        assert_eq!(
            inspection.blocking_error(),
            Some(tools::PdfToolError::Encrypted)
        );

        let mut engine = PdfiumEngine;
        assert!(
            engine.page_count(&path).is_err(),
            "PDFium must refuse the encrypted copy without a password"
        );
        assert!(set_pdf_password(&path, "wrong-password").is_err());
        set_pdf_password(&path, password).expect("correct password unlocks with PDFium");
        assert_eq!(engine.page_count(&path).unwrap(), 2);
        let text = engine.extract_text(&path, 0).unwrap();
        assert!(text.contains("Secret page"), "{text}");

        let decrypted =
            Document::load_with_options(&path, lopdf::LoadOptions::with_password(password))
                .expect("lopdf verifies the encrypted copy with the password");
        assert_eq!(decrypted.get_pages().len(), 2);
        assert!(
            Document::load_with_options(&path, lopdf::LoadOptions::with_password("wrong")).is_err(),
            "wrong password is rejected independently"
        );
    }
    assert_eq!(
        tools::protect_pdf(&source, "", PdfEncryption::Aes256, &cancel).unwrap_err(),
        tools::PdfToolError::InvalidPassword("Enter a password to protect the copy".to_owned())
    );
    let long = "a".repeat(128);
    assert!(tools::protect_pdf(&source, &long, PdfEncryption::Aes256, &cancel).is_err());
    assert_eq!(
        std::fs::read(&source).unwrap(),
        simple_pdf(&["Secret page", "Second secret"])
    );
}

#[test]
fn cancellation_stops_before_writing_any_work() {
    let dir = TestDir::new("cancel");
    let source = dir.write("source.pdf", &simple_pdf(&["One", "Two"]));
    let cancel = Cancellation::new();
    cancel.cancel();
    assert_eq!(
        tools::extract_pages(&source, &[0], &cancel).unwrap_err(),
        tools::PdfToolError::Cancelled
    );
    assert_eq!(
        tools::compress_pdf(&source, &CompressOptions::default(), &cancel).unwrap_err(),
        tools::PdfToolError::Cancelled
    );
    assert_eq!(
        tools::protect_pdf(&source, "secret", PdfEncryption::Aes256, &cancel).unwrap_err(),
        tools::PdfToolError::Cancelled
    );
    assert!(
        tools::inspect_pdf(&source).is_ok(),
        "inspection is read-only and quick"
    );
}

fn with_page_content(bytes: &[u8], page_index: usize, content: &str) -> Vec<u8> {
    let mut doc = Document::load_mem(bytes).unwrap();
    let page_ids: Vec<ObjectId> = doc.get_pages().into_values().collect();
    let page_id = page_ids[page_index];
    let contents = doc
        .get_dictionary(page_id)
        .unwrap()
        .get(b"Contents")
        .unwrap()
        .clone();
    let Object::Reference(stream_id) = contents else {
        panic!("expected an indirect content stream");
    };
    match doc.get_object_mut(stream_id).unwrap() {
        Object::Stream(stream) => stream.set_content(content.as_bytes().to_vec()),
        _ => panic!("expected a content stream"),
    }
    let mut out = Vec::new();
    doc.save_to(&mut out).unwrap();
    out
}

#[test]
fn watermark_text_is_upright_for_horizontal_and_diagonal_angles() {
    let Some(_) = engine() else { return };
    let dir = TestDir::new("watermark-orientation");
    let source = dir.write("blank.pdf", &build_pdf(&[PageSpec::text("")]).bytes);
    let cancel = Cancellation::new();
    for angle in [0.0f32, 45.0] {
        let spec = WatermarkSpec {
            text: "F".to_owned(),
            size_pt: 120.0,
            opacity: 1.0,
            angle_deg: angle,
            color: [0.0, 0.0, 0.0],
        };
        let stamped = tools::add_watermark(&source, &[0], &spec, &cancel).unwrap();
        let path = dir.write(&format!("stamped-{angle}.pdf"), &stamped);
        let before = render(&source, 0, 400);
        let after = render(&path, 0, 400);
        let bbox = changed_bbox(&before, &after).expect("watermark rendered");
        let radians = angle.to_radians();
        let (sin, cos) = (radians.sin(), radians.cos());
        // Screen-space direction of the stamp's local glyph-up axis.
        let (up_x, up_y) = (-sin, -cos);
        let cx = after.width as f32 / 2.0;
        let cy = after.height as f32 / 2.0;
        let mut projections = Vec::new();
        let mut min_up = f32::INFINITY;
        let mut max_up = f32::NEG_INFINITY;
        for y in 0..after.height {
            for x in 0..after.width {
                let index = ((y * after.width + x) * 4) as usize;
                if before.rgba[index..index + 4] != after.rgba[index..index + 4] {
                    let up = (x as f32 - cx) * up_x + (y as f32 - cy) * up_y;
                    min_up = min_up.min(up);
                    max_up = max_up.max(up);
                    projections.push(up);
                }
            }
        }
        let band = ((max_up - min_up) * 0.25).max(1.0);
        let top_band = projections
            .iter()
            .filter(|up| **up >= max_up - band)
            .count();
        let bottom_band = projections
            .iter()
            .filter(|up| **up <= min_up + band)
            .count();
        assert!(
            top_band > bottom_band,
            "angle {angle}: upright F keeps its crossbars toward glyph-up ({top_band} vs {bottom_band}), bbox {bbox:?}"
        );
    }
}

#[test]
fn stamps_reset_active_source_transforms_and_clipping() {
    let Some(_) = engine() else { return };
    let dir = TestDir::new("stamp-isolation");
    let base = build_pdf(&[PageSpec::text("Infected page")]);
    let infected = with_page_content(&base.bytes, 0, "0.5 0 0 0.5 100 100 cm 0 0 80 80 re W n\n");
    let source = dir.write("infected.pdf", &infected);
    let cancel = Cancellation::new();

    let watermark = tools::add_watermark(
        &source,
        &[0],
        &WatermarkSpec {
            text: "CONFIDENTIAL".to_owned(),
            size_pt: 40.0,
            opacity: 0.35,
            angle_deg: 45.0,
            color: [0.75, 0.1, 0.12],
        },
        &cancel,
    )
    .unwrap();
    let watermark_path = dir.write("watermark.pdf", &watermark);
    let before = render(&source, 0, 260);
    let after = render(&watermark_path, 0, 260);
    let before_signature = render(&source, 0, 300);
    let bbox = changed_bbox(&before, &after).expect("watermark is not clipped away");
    let center_x = (bbox[0] + bbox[2]) as f32 / 2.0 / before.width as f32;
    let center_y = (bbox[1] + bbox[3]) as f32 / 2.0 / before.height as f32;
    assert!(
        (center_x - 0.5).abs() < 0.16 && (center_y - 0.5).abs() < 0.16,
        "watermark stays centered despite source transform ({center_x:.2}, {center_y:.2})"
    );

    let signature = rgba_png(240, 80, |_, _| [12, 24, 120, 255]);
    let placement = SignaturePlacement::default();
    let stamp = |name: &str, image: bool, expect_anchor: StampAnchor| {
        let output = if image {
            tools::stamp_signature_image(&source, &[0], &signature, false, placement, &cancel)
        } else {
            let ink =
                tools::normalize_ink_strokes(&[vec![[0.1, 0.4], [0.4, 0.6], [0.8, 0.3]]], 2.2);
            tools::stamp_signature_ink(&source, &[0], &ink, [0.05, 0.12, 0.5], placement, &cancel)
        }
        .unwrap();
        let path = dir.write(name, &output);
        let after = render(&path, 0, 300);
        let changed =
            changed_bbox(&before_signature, &after).unwrap_or_else(|| panic!("{name} is visible"));
        let inspection = tools::inspect_pdf(&path).unwrap();
        let info = inspection.page_info(0).unwrap();
        let rect = info.stamp_rect(expect_anchor, placement.width_fraction, 3.0);
        let scale = after.width as f32 / info.display_size().0;
        assert!(
            changed[0] as f32 >= rect.x * scale - 8.0
                && changed[2] as f32 <= (rect.x + rect.width) * scale + 8.0
                && changed[1] as f32 >= rect.y * scale - 8.0
                && changed[3] as f32 <= (rect.y + rect.height) * scale + 8.0,
            "{name} lands in the planned stamp box despite source clip: {changed:?} vs {rect:?}"
        );
    };
    stamp("signature-image.pdf", true, placement.anchor);
    let ink = tools::normalize_ink_strokes(&[vec![[0.1, 0.4], [0.4, 0.6], [0.8, 0.3]]], 2.2);
    let rect = tools::inspect_pdf(&source)
        .unwrap()
        .page_info(0)
        .unwrap()
        .stamp_rect(placement.anchor, placement.width_fraction, ink.aspect);
    let output =
        tools::stamp_signature_ink(&source, &[0], &ink, [0.05, 0.12, 0.5], placement, &cancel)
            .unwrap();
    let ink_path = dir.write("signature-ink.pdf", &output);
    let after = render(&ink_path, 0, 300);
    let changed = changed_bbox(&before_signature, &after).expect("ink signature is visible");
    let scale = after.width as f32 / 612.0;
    assert!(
        changed[0] as f32 >= rect.x * scale - 8.0
            && changed[2] as f32 <= (rect.x + rect.width) * scale + 8.0,
        "ink lands in the planned box: {changed:?} vs {rect:?}"
    );
}

#[test]
fn inspect_detects_signature_fields_in_indirect_arrays() {
    let Some(_) = engine() else { return };
    let dir = TestDir::new("indirect-signature");
    let cancel = Cancellation::new();
    let mut doc = Document::load_mem(&simple_pdf(&["Indirect signature"])).unwrap();
    let field = Object::Dictionary(dictionary! {
        "FT" => "Sig",
        "T" => Object::string_literal("Inline approval"),
        "V" => Object::Dictionary(dictionary! {
            "Type" => "Sig",
            "Filter" => "Adobe.PPKLite",
        }),
    });
    let fields_id = doc.add_object(Object::Array(vec![field]));
    doc.catalog_mut().unwrap().set(
        "AcroForm",
        Object::Dictionary(dictionary! {
            "Fields" => Object::Reference(fields_id),
            "SigFlags" => Object::Integer(3),
        }),
    );
    let mut bytes = Vec::new();
    doc.save_to(&mut bytes).unwrap();
    let path = dir.write("indirect-fields.pdf", &bytes);
    let inspection = tools::inspect_pdf(&path).unwrap();
    assert!(
        inspection.signed,
        "indirect Fields array must mark the PDF signed"
    );
    assert_eq!(
        tools::extract_pages(&path, &[0], &cancel).unwrap_err(),
        tools::PdfToolError::Signed
    );

    let mut doc = Document::load_mem(&simple_pdf(&["Inline array signature"])).unwrap();
    let sig_id = doc.add_object(Object::Array(vec![Object::Dictionary(dictionary! {
        "Type" => "Sig",
        "Filter" => "Adobe.PPKLite",
    })]));
    let holder = doc.add_object(dictionary! {
        "Type" => "Data",
        "Entry" => Object::Reference(sig_id),
    });
    doc.catalog_mut()
        .unwrap()
        .set("Extensions", Object::Reference(holder));
    let mut bytes = Vec::new();
    doc.save_to(&mut bytes).unwrap();
    let nested = dir.write("nested-array.pdf", &bytes);
    assert!(tools::inspect_pdf(&nested).unwrap().signed);
}

#[test]
fn page_surgery_keeps_valid_open_actions_and_drops_removed_targets() {
    let dir = TestDir::new("open-action");
    let cancel = Cancellation::new();
    let base = simple_pdf(&["One", "Two", "Three"]);

    let mut doc = Document::load_mem(&base).unwrap();
    let ids: Vec<ObjectId> = doc.get_pages().into_values().collect();
    doc.catalog_mut().unwrap().set(
        "OpenAction",
        Object::Dictionary(dictionary! {
            "S" => "GoTo",
            "D" => Object::Array(vec![Object::Reference(ids[1]), "Fit".into()]),
        }),
    );
    let mut bytes = Vec::new();
    doc.save_to(&mut bytes).unwrap();
    let source = dir.write("goto-removed.pdf", &bytes);
    let extracted = tools::extract_pages(&source, &[0], &cancel).unwrap();
    let extracted_path = dir.write("goto-removed-out.pdf", &extracted);
    let out = Document::load(&extracted_path).unwrap();
    assert!(
        out.catalog().unwrap().get(b"OpenAction").is_err(),
        "GoTo action targeting a removed page is dropped"
    );

    let mut doc = Document::load_mem(&base).unwrap();
    let ids: Vec<ObjectId> = doc.get_pages().into_values().collect();
    let dest_id = doc.add_object(Object::Array(vec![Object::Reference(ids[0]), "Fit".into()]));
    doc.catalog_mut()
        .unwrap()
        .set("OpenAction", Object::Reference(dest_id));
    let mut bytes = Vec::new();
    doc.save_to(&mut bytes).unwrap();
    let source = dir.write("indirect-dest.pdf", &bytes);
    let extracted = tools::extract_pages(&source, &[0], &cancel).unwrap();
    let extracted_path = dir.write("indirect-dest-out.pdf", &extracted);
    let out = Document::load(&extracted_path).unwrap();
    let action = out.catalog().unwrap().get(b"OpenAction").unwrap();
    let resolved = match action {
        Object::Reference(id) => out.get_object(*id).unwrap().clone(),
        other => other.clone(),
    };
    let out_page = out.get_pages().into_values().next().unwrap();
    assert_eq!(
        resolved.as_array().unwrap()[0].as_reference().unwrap(),
        out_page,
        "indirect destination to a kept page survives"
    );

    let mut doc = Document::load_mem(&base).unwrap();
    let ids: Vec<ObjectId> = doc.get_pages().into_values().collect();
    doc.catalog_mut().unwrap().set(
        "Dests",
        Object::Dictionary(dictionary! {
            "intro" => Object::Array(vec![Object::Reference(ids[1]), "Fit".into()]),
        }),
    );
    doc.catalog_mut().unwrap().set(
        "OpenAction",
        Object::Dictionary(dictionary! {
            "S" => "GoTo",
            "D" => Object::string_literal("intro"),
        }),
    );
    let mut bytes = Vec::new();
    doc.save_to(&mut bytes).unwrap();
    let source = dir.write("named-goto.pdf", &bytes);
    let extracted = tools::extract_pages(&source, &[1], &cancel).unwrap();
    let extracted_path = dir.write("named-goto-out.pdf", &extracted);
    let out = Document::load(&extracted_path).unwrap();
    let out_page = out.get_pages().into_values().next().unwrap();
    let action = out.catalog().unwrap().get(b"OpenAction").unwrap().clone();
    let dict = action.as_dict().unwrap();
    let dest = dict.get(b"D").unwrap().as_array().unwrap();
    assert_eq!(dest[0].as_reference().unwrap(), out_page);
    assert!(out.catalog().unwrap().get(b"Dests").is_err());
}

#[test]
fn partial_merge_does_not_clone_unselected_source_pages() {
    let dir = TestDir::new("merge-bounded");
    let cancel = Cancellation::new();
    let first = dir.write("first.pdf", &simple_pdf(&["Cover"]));
    let mut doc = Document::load_mem(&simple_pdf(&["Keep one", "Excluded two"])).unwrap();
    let ids: Vec<ObjectId> = doc.get_pages().into_values().collect();
    let widget = doc.add_object(dictionary! {
        "Type" => "Annot",
        "Subtype" => "Widget",
        "FT" => "Btn",
        "T" => Object::string_literal("Choice"),
        "Rect" => Object::Array(vec![10.into(), 10.into(), 40.into(), 40.into()]),
        "P" => Object::Reference(ids[1]),
    });
    let field = doc.add_object(dictionary! {
        "FT" => "Btn",
        "T" => Object::string_literal("Group"),
        "Kids" => Object::Array(vec![Object::Reference(widget)]),
    });
    doc.get_dictionary_mut(ids[0])
        .unwrap()
        .set("Annots", Object::Array(vec![Object::Reference(field)]));
    let mut second_bytes = Vec::new();
    doc.save_to(&mut second_bytes).unwrap();
    let second = dir.write("second.pdf", &second_bytes);
    let merged = tools::merge_pdfs(
        &[
            MergeSource {
                path: first,
                pages: None,
            },
            MergeSource {
                path: second,
                pages: Some(vec![0]),
            },
        ],
        &cancel,
    )
    .unwrap();
    let out = Document::load_mem(&merged).unwrap();
    assert_eq!(out.get_pages().len(), 2);
    let page_objects = out
        .objects
        .values()
        .filter(|object| {
            object
                .as_dict()
                .ok()
                .and_then(|dict| dict.get(b"Type").ok())
                .and_then(|value| value.as_name().ok())
                .is_some_and(|name| name == b"Page")
        })
        .count();
    assert_eq!(
        page_objects, 2,
        "unselected source page must not be cloned into the merged file"
    );
}
