use super::*;
use crate::view;
use image::{DynamicImage, ImageFormat, RgbaImage};
use lopdf::{Dictionary, Document, Object, Stream, dictionary};
use rune::{Env, Runtime};
use std::io::Cursor;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};
use studium_pdf::tools::PageInfo;

struct TestDir {
    path: PathBuf,
}

impl TestDir {
    fn new(name: &str) -> Self {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let path = std::env::temp_dir().join(format!(
            "studium-app-pdf-tools-{}-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed),
            name
        ));
        let _ = std::fs::remove_dir_all(&path);
        std::fs::create_dir_all(&path).unwrap();
        Self { path }
    }

    fn join(&self, name: &str) -> PathBuf {
        self.path.join(name)
    }

    fn write(&self, name: &str, bytes: &[u8]) -> PathBuf {
        let path = self.join(name);
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).unwrap();
        }
        std::fs::write(&path, bytes).unwrap();
        path
    }

    fn mkdir(&self, name: &str) -> PathBuf {
        let path = self.join(name);
        std::fs::create_dir_all(&path).unwrap();
        path
    }

    fn db(&self, name: &str) -> PathBuf {
        self.path.join(format!("{name}.db"))
    }
}

impl Drop for TestDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.path);
    }
}

fn new_state(dir: &TestDir, name: &str) -> State {
    let db = dir.db(name);
    State::with_db(&db)
}

fn pdf_bytes(pages: &[(f32, f32, String)], padding_lines: usize) -> Vec<u8> {
    let mut doc = Document::with_version("1.5");
    let pages_id = doc.new_object_id();
    let font_id = doc.add_object(dictionary! {
        "Type" => "Font",
        "Subtype" => "Type1",
        "BaseFont" => "Helvetica",
        "Encoding" => "WinAnsiEncoding",
    });
    let padding = "%AAAA padding line AAAAAAAAAAAAAAAAAAAAAAAAAAAAAA\n".repeat(padding_lines);
    let mut page_ids = Vec::new();
    for (width, height, label) in pages {
        let content = format!("BT /F1 14 Tf 20 40 Td ({label}) Tj ET\n{padding}");
        let content_id = doc.add_object(Stream::new(Dictionary::new(), content.into_bytes()));
        let page_id = doc.add_object(Object::Dictionary(dictionary! {
            "Type" => "Page",
            "Parent" => Object::Reference(pages_id),
            "MediaBox" => Object::Array(vec![
                0.into(),
                0.into(),
                Object::Real((*width) as f64),
                Object::Real((*height) as f64),
            ]),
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
    bytes
}

fn widths_pdf(widths: &[f32], padding_lines: usize) -> Vec<u8> {
    let pages: Vec<(f32, f32, String)> = widths
        .iter()
        .enumerate()
        .map(|(index, width)| (*width, 300.0, format!("Page {}", index + 1)))
        .collect();
    pdf_bytes(&pages, padding_lines)
}

fn png_bytes(width: u32, height: u32, pixel: impl Fn(u32, u32) -> [u8; 4]) -> Vec<u8> {
    let mut image = RgbaImage::new(width, height);
    for y in 0..height {
        for x in 0..width {
            image.put_pixel(x, y, image::Rgba(pixel(x, y)));
        }
    }
    let mut cursor = Cursor::new(Vec::new());
    DynamicImage::ImageRgba8(image)
        .write_to(&mut cursor, ImageFormat::Png)
        .unwrap();
    cursor.into_inner()
}

fn pump_until<F>(state: &mut State, mut done: F) -> bool
where
    F: FnMut(&mut State) -> bool,
{
    let start = Instant::now();
    loop {
        poll_pdf_tools_core(state);
        if done(state) {
            return true;
        }
        if start.elapsed() > Duration::from_secs(15) {
            return false;
        }
        std::thread::sleep(Duration::from_millis(4));
    }
}

fn load_source(state: &mut State, path: &Path) {
    add_source_path(state, path.to_path_buf(), "sample".to_owned(), false);
    let done = pump_until(state, |s| {
        s.pdf_tools.source_ready().is_some()
            || s.pdf_tools
                .active_source()
                .is_some_and(|source| source.inspection_error.is_some())
    });
    assert!(done, "inspection worker timed out");
    let source = state
        .pdf_tools
        .active_source()
        .expect("active source after add");
    assert!(
        source.inspection_error.is_none(),
        "source inspection failed: {:?}",
        source.inspection_error
    );
    assert!(state.pdf_tools.source_ready().is_some());
}

fn set_output(state: &mut State, dir: &Path, name: &str) {
    state.pdf_tools.output_dir = Some(dir.to_path_buf());
    state.pdf_tools.output_dir_user_set = true;
    state.pdf_tools.output_name = TextEdit::new(name);
}

fn run_export(state: &mut State) -> ExportResultView {
    export_clicked(state);
    assert!(
        state.pdf_tools.running.is_some(),
        "export did not start; plan errors: {:?}",
        plan_export(&state.pdf_tools, false).errors
    );
    assert!(
        pump_until(state, |s| s.pdf_tools.running.is_none()),
        "export worker timed out"
    );
    state
        .pdf_tools
        .result
        .take()
        .expect("export should leave a visible result")
}

fn success_output(result: ExportResultView) -> PathBuf {
    assert_eq!(
        result.kind,
        ResultKind::Success,
        "export failed: {} — {}",
        result.headline,
        result.detail
    );
    assert!(!result.outputs.is_empty());
    assert!(result.outputs.iter().all(|file| file.path.is_file()));
    result.outputs[0].path.clone()
}

fn resolve_obj(doc: &Document, object: &Object) -> Object {
    let mut current = object.clone();
    for _ in 0..16 {
        match current {
            Object::Reference(id) => match doc.get_object(id) {
                Ok(next) => current = next.clone(),
                Err(_) => return Object::Null,
            },
            other => return other,
        }
    }
    current
}

fn object_number(object: &Object) -> Option<f32> {
    match object {
        Object::Integer(value) => Some(*value as f32),
        Object::Real(value) => Some(*value as f32),
        _ => None,
    }
}

fn page_sizes(doc: &Document) -> Vec<(f32, f32)> {
    let mut sizes = Vec::new();
    for id in doc.get_pages().into_values() {
        let mut current = id;
        let mut size = None;
        for _ in 0..8 {
            let dict = doc.get_dictionary(current).expect("page dictionary");
            if let Ok(object) = dict.get(b"MediaBox") {
                if let Object::Array(array) = resolve_obj(doc, object) {
                    let x0 = object_number(&array[0]).expect("MediaBox x0");
                    let y0 = object_number(&array[1]).expect("MediaBox y0");
                    let x1 = object_number(&array[2]).expect("MediaBox x1");
                    let y1 = object_number(&array[3]).expect("MediaBox y1");
                    size = Some(((x1 - x0).abs(), (y1 - y0).abs()));
                    break;
                }
            }
            match dict.get(b"Parent") {
                Ok(Object::Reference(parent)) => current = *parent,
                _ => break,
            }
        }
        sizes.push(size.expect("page MediaBox"));
    }
    sizes
}

fn page_widths(doc: &Document) -> Vec<f32> {
    page_sizes(doc)
        .into_iter()
        .map(|(width, _)| width)
        .collect()
}

fn page_has_resource(doc: &Document, page_index: u32, category: &[u8], name: &[u8]) -> bool {
    let pages = doc.get_pages();
    let Some(&id) = pages.get(&(page_index + 1)) else {
        return false;
    };
    let mut current = id;
    for _ in 0..8 {
        let dict = doc.get_dictionary(current).expect("page dictionary");
        if let Ok(object) = dict.get(b"Resources") {
            if let Object::Dictionary(resources) = resolve_obj(doc, object) {
                if let Ok(category_object) = resources.get(category) {
                    if let Object::Dictionary(category_dict) = resolve_obj(doc, category_object) {
                        return category_dict.has(name);
                    }
                }
            }
            return false;
        }
        match dict.get(b"Parent") {
            Ok(Object::Reference(parent)) => current = *parent,
            _ => break,
        }
    }
    false
}

fn inspection(pages: u32, file_bytes: u64) -> DocumentInspection {
    DocumentInspection {
        page_count: pages,
        encrypted: false,
        signed: false,
        has_forms: false,
        has_xfa_form: false,
        has_attachments: false,
        pages: vec![
            PageInfo {
                width_pt: 612.0,
                height_pt: 792.0,
                rotation: 0,
            };
            pages as usize
        ],
        file_bytes,
    }
}

fn ready_tools(dir: &TestDir, pages: u32) -> (PdfToolsState, PathBuf) {
    let out = dir.mkdir("out");
    let source = dir.write("sample.pdf", b"%PDF-1.5\n");
    let mut tools = PdfToolsState::default_state();
    tools.sources.push(ToolSource {
        path: source.clone(),
        label: "sample".to_owned(),
        from_library: false,
        loading: false,
        inspection: Some(inspection(pages, 12_345)),
        inspection_error: None,
    });
    tools.active_source = Some(0);
    tools.reorder = (0..pages).collect();
    tools.output_dir = Some(out);
    tools.output_dir_user_set = true;
    tools.output_name = TextEdit::new("sample-extract.pdf");
    (tools, source)
}

#[test]
fn pdf_tools_names_and_page_summaries_are_safe() {
    assert_eq!(format_page_list(&[1, 2, 3, 6]), "Pages 2–4, 7");
    assert_eq!(format_page_list(&[0]), "Page 1");
    assert_eq!(format_page_list(&[]), "No pages");
    assert_eq!(format_file_size(512), "512 B");
    assert_eq!(format_file_size(1536), "2 KB");
    assert_eq!(format_file_size(1024 * 1024 * 3 / 2), "1.5 MB");

    assert_eq!(sanitize_output_name("report.pdf", "fallback"), "report.pdf");
    assert_eq!(
        sanitize_output_name("  report.PDF  ", "fallback"),
        "report.pdf"
    );
    assert_eq!(sanitize_output_name("CON", "fallback"), "_CON.pdf");
    assert_eq!(sanitize_output_name("lpt1.pdf", "fallback"), "_lpt1.pdf");
    assert_eq!(sanitize_output_name("...", "fallback"), "fallback.pdf");
    assert_eq!(sanitize_output_name("", "my-doc"), "my-doc.pdf");
    let hostile = sanitize_output_name("../a/b:c?*<>|\\\u{7}.pdf", "fallback");
    assert!(hostile.ends_with(".pdf"));
    assert!(!hostile.contains('/') && !hostile.contains('\\') && !hostile.contains(':'));
    assert!(!hostile.contains('?') && !hostile.contains('*') && !hostile.contains('\u{7}'));
    assert_eq!(hostile.matches("..").count(), 0);
    let long = format!("{}.pdf", "word ".repeat(80));
    let clipped = sanitize_output_name(&long, "fallback");
    assert!(clipped.len() <= 114, "{}", clipped.len());
    assert!(clipped.ends_with(".pdf"));
    let cjk = format!("{}.pdf", "報告".repeat(60));
    let clipped_cjk = sanitize_output_name(&cjk, "fallback");
    assert!(
        clipped_cjk.len() <= 114 && clipped_cjk.ends_with(".pdf"),
        "{} bytes",
        clipped_cjk.len()
    );
    assert!(clipped_cjk.chars().all(|character| character == '報'
        || character == '告'
        || character == '.'
        || character == 'p'
        || character == 'd'
        || character == 'f'));
}

#[test]
fn pdf_tools_planner_validates_each_tool_without_leaking_passwords() {
    let dir = TestDir::new("plan");
    let (mut tools, source) = ready_tools(&dir, 4);

    tools.tool = PdfToolKind::Pages;
    let plan = plan_export(&tools, true);
    assert!(
        plan.errors
            .iter()
            .any(|error| error.contains("Select at least one page"))
    );
    assert!(plan.request.is_none());
    tools.selected_pages = BTreeSet::from([0, 2]);
    let plan = plan_export(&tools, true);
    assert!(matches!(plan.request, Some(ExportRequest::Extract { .. })));
    assert_eq!(plan.export_label, "Extract 2 pages");

    tools.pages_action = PagesAction::Delete;
    tools.selected_pages = (0..4).collect();
    let plan = plan_export(&tools, true);
    assert!(plan.errors.iter().any(|error| error.contains("empty PDF")));
    tools.selected_pages = BTreeSet::from([1]);
    let plan = plan_export(&tools, true);
    assert!(matches!(plan.request, Some(ExportRequest::Delete { .. })));
    assert_eq!(plan.export_label, "Remove 1 page");

    tools.pages_action = PagesAction::Reorder;
    let plan = plan_export(&tools, true);
    assert!(
        plan.errors
            .iter()
            .any(|error| error.contains("Move a page"))
    );
    tools.reorder = vec![3, 1, 0, 2];
    let plan = plan_export(&tools, true);
    assert!(matches!(plan.request, Some(ExportRequest::Reorder { .. })));

    tools.output_name = TextEdit::new("sample.pdf");
    tools.output_dir = Some(source.parent().unwrap().to_path_buf());
    let plan = plan_export(&tools, true);
    assert!(
        plan.errors
            .iter()
            .any(|error| error.contains("never overwrites"))
    );
    tools.output_dir = Some(dir.mkdir("out2"));
    tools.output_name = TextEdit::new("sample-reordered.pdf");

    tools.tool = PdfToolKind::Split;
    tools.split_choice = SplitChoice::EveryPage;
    let plan = plan_export(&tools, true);
    assert!(matches!(plan.request, Some(ExportRequest::Split { .. })));
    assert_eq!(plan.outputs.len(), 4);
    tools.split_choice = SplitChoice::Ranges;
    tools.split_ranges = TextEdit::new("1-2, 4");
    let plan = plan_export(&tools, true);
    assert!(matches!(plan.request, Some(ExportRequest::Split { .. })));
    assert_eq!(plan.outputs.len(), 2);
    assert!(
        plan.lines
            .iter()
            .any(|(label, value)| label == "Result" && value == "2 PDFs · 3 pages"),
        "split plan counts pages across output ranges: {:?}",
        plan.lines
    );
    tools.split_ranges = TextEdit::new("0-9");
    let plan = plan_export(&tools, true);
    assert!(!plan.errors.is_empty());
    assert!(plan.request.is_none());

    tools.tool = PdfToolKind::Merge;
    let plan = plan_export(&tools, true);
    assert!(
        plan.errors
            .iter()
            .any(|error| error.contains("at least two"))
    );
    assert_eq!(plan.export_label, "Merge PDFs");
    tools.merge_sources.push(tools.sources[0].clone());
    tools.merge_sources.push(ToolSource {
        path: dir.join("second.pdf"),
        label: "second".to_owned(),
        from_library: false,
        loading: false,
        inspection: Some(inspection(2, 900)),
        inspection_error: None,
    });
    let plan = plan_export(&tools, true);
    assert!(matches!(plan.request, Some(ExportRequest::Merge { .. })));
    assert_eq!(plan.export_label, "Merge 2 PDFs");
    assert!(
        plan.warnings
            .iter()
            .any(|warning| warning.contains("copies pages only"))
            == false
    );

    tools.tool = PdfToolKind::Compress;
    let plan = plan_export(&tools, true);
    assert!(matches!(plan.request, Some(ExportRequest::Compress { .. })));
    assert!(
        plan.warnings
            .iter()
            .any(|warning| warning.contains("no file is written"))
    );
    tools.compress_reduce_images = true;
    tools.compress_max_edge = 1600;
    tools.compress_jpeg_quality = 82;
    let plan = plan_export(&tools, true);
    assert!(
        plan.warnings
            .iter()
            .any(|warning| warning.contains("lossy"))
    );

    tools.tool = PdfToolKind::Watermark;
    tools.watermark_text = TextEdit::new("");
    let plan = plan_export(&tools, true);
    assert!(
        plan.errors
            .iter()
            .any(|error| error.contains("watermark text"))
    );
    tools.watermark_text = TextEdit::new("DRAFT");
    tools.watermark_size_pt = 400.0;
    let plan = plan_export(&tools, true);
    assert!(
        plan.errors
            .iter()
            .any(|error| error.contains("between 6 and 200"))
    );
    tools.watermark_size_pt = 52.0;
    tools.watermark_scope = WatermarkScope::Selected;
    tools.selected_pages.clear();
    let plan = plan_export(&tools, true);
    assert!(
        plan.errors
            .iter()
            .any(|error| error.contains("Select at least one page"))
    );
    tools.selected_pages = BTreeSet::from([1, 3]);
    let plan = plan_export(&tools, true);
    match plan.request {
        Some(ExportRequest::Watermark { pages, .. }) => assert_eq!(pages, vec![1, 3]),
        other => panic!("expected watermark request, got {}", other.is_some()),
    }

    tools.tool = PdfToolKind::Signature;
    tools.signature_mode = SignatureMode::Image;
    let plan = plan_export(&tools, true);
    assert!(
        plan.errors
            .iter()
            .any(|error| error.contains("Choose a signature image"))
    );
    tools.signature_mode = SignatureMode::Draw;
    let plan = plan_export(&tools, true);
    assert!(
        plan.errors
            .iter()
            .any(|error| error.contains("Draw your signature"))
    );
    tools.signature_raw_paths = vec![vec![[0.1, 0.5], [0.4, 0.2], [0.8, 0.7]]];
    let plan = plan_export(&tools, true);
    assert!(matches!(
        plan.request,
        Some(ExportRequest::SignatureInk { .. })
    ));

    tools.tool = PdfToolKind::Images;
    let plan = plan_export(&tools, true);
    assert!(
        plan.errors
            .iter()
            .any(|error| error.contains("at least one image"))
    );
    assert_eq!(plan.export_label, "Create PDF");
    tools.images.push(ImageEntry {
        path: dir.join("one.png"),
        state: ImageEntryState::Ready {
            bytes: Arc::new(vec![1, 2, 3]),
            display_width: 100,
            display_height: 50,
            preview: SignatureImagePreview {
                width: 100,
                height: 50,
                pixels: Pixels::new(),
            },
        },
    });
    tools.images_fit = ImagePageFit::A4;
    tools.images_margin_pt = 24.0;
    let plan = plan_export(&tools, true);
    assert!(matches!(plan.request, Some(ExportRequest::Images { .. })));
    assert_eq!(plan.export_label, "Create PDF from 1 image");

    tools.tool = PdfToolKind::Password;
    const SECRET: &str = "s3cret-Zebra-91";
    tools.password = TextEdit::new(SECRET);
    tools.password_confirm = TextEdit::new("different");
    let plan = plan_export(&tools, true);
    assert!(
        plan.errors
            .iter()
            .any(|error| error.contains("do not match"))
    );
    assert!(plan.errors.iter().all(|error| !error.contains(SECRET)));
    assert!(!plan.fingerprint.contains(SECRET));
    tools.password_confirm = TextEdit::new(SECRET);
    let plan_one = plan_export(&tools, true);
    assert!(matches!(
        plan_one.request,
        Some(ExportRequest::Password { .. })
    ));
    tools.password = TextEdit::new("another-pass-42");
    tools.password_confirm = TextEdit::new("another-pass-42");
    let plan_two = plan_export(&tools, true);
    assert_eq!(plan_one.fingerprint, plan_two.fingerprint);
    assert!(!plan_two.fingerprint.contains(SECRET));
    assert!(!plan_two.fingerprint.contains("another-pass-42"));
    assert!(!plan_two.destination_preview.contains(SECRET));
}

#[test]
fn pdf_tools_pages_exports_extract_delete_and_reorder_real_files() {
    let dir = TestDir::new("pages");
    let source = dir.write("source.pdf", &widths_pdf(&[200.0, 210.0, 220.0, 230.0], 0));
    let out = dir.mkdir("out");
    let source_bytes = std::fs::read(&source).unwrap();
    let mut state = new_state(&dir, "pages");
    load_source(&mut state, &source);

    toggle_page(&mut state, 0);
    toggle_page(&mut state, 2);
    set_output(&mut state, &out, "extract.pdf");
    let result = run_export(&mut state);
    assert_eq!(result.headline, "Extracted 2 pages");
    let extracted = success_output(result);
    assert_eq!(extracted, out.join("extract.pdf"));
    let doc = Document::load(&extracted).unwrap();
    assert_eq!(page_widths(&doc), vec![200.0, 220.0]);
    assert_eq!(
        std::fs::read(&source).unwrap(),
        source_bytes,
        "source is untouched"
    );

    clear_page_selection(&mut state);
    toggle_page(&mut state, 1);
    set_pages_action(&mut state, PagesAction::Delete);
    set_output(&mut state, &out, "removed.pdf");
    let result = run_export(&mut state);
    assert_eq!(result.headline, "Removed 1 page");
    let removed = success_output(result);
    let doc = Document::load(&removed).unwrap();
    assert_eq!(page_widths(&doc), vec![200.0, 220.0, 230.0]);
    assert_eq!(std::fs::read(&source).unwrap(), source_bytes);

    set_pages_action(&mut state, PagesAction::Reorder);
    assert_eq!(state.pdf_tools.reorder, vec![0, 1, 2, 3]);
    move_page_in_order(&mut state, 3, -1);
    move_page_in_order(&mut state, 3, -1);
    move_page_in_order(&mut state, 1, 1);
    assert_eq!(state.pdf_tools.reorder, vec![0, 3, 2, 1]);
    state.pdf_tools.reorder = vec![3, 1, 0, 2];
    set_output(&mut state, &out, "reordered.pdf");
    let result = run_export(&mut state);
    assert_eq!(result.headline, "Reordered 4 pages");
    let reordered = success_output(result);
    let doc = Document::load(&reordered).unwrap();
    assert_eq!(page_widths(&doc), vec![230.0, 210.0, 200.0, 220.0]);
    assert_eq!(std::fs::read(&source).unwrap(), source_bytes);

    clear_page_selection(&mut state);
    set_pages_action(&mut state, PagesAction::Extract);
    set_output(&mut state, &source.parent().unwrap(), "source.pdf");
    let plan = plan_export(&state.pdf_tools, true);
    assert!(
        plan.errors
            .iter()
            .any(|error| error.contains("never overwrites"))
    );
    export_clicked(&mut state);
    assert!(state.pdf_tools.running.is_none());
    assert!(state.pdf_tools.overwrite_pending.is_none());
    assert_eq!(std::fs::read(&source).unwrap(), source_bytes);
}

#[test]
fn pdf_tools_split_and_merge_keep_order_and_respect_overwrite_confirmation() {
    let dir = TestDir::new("split-merge");
    let source = dir.write("parts.pdf", &widths_pdf(&[200.0, 210.0, 220.0, 230.0], 0));
    let out = dir.mkdir("out");
    let source_bytes = std::fs::read(&source).unwrap();
    let mut state = new_state(&dir, "split-merge");
    load_source(&mut state, &source);
    select_tool(&mut state, PdfToolKind::Split);
    set_output(&mut state, &out, "parts.pdf");

    let result = run_export(&mut state);
    assert_eq!(result.headline, "Split into 4 PDFs");
    assert_eq!(result.outputs.len(), 4);
    let mut names: Vec<String> = result
        .outputs
        .iter()
        .map(|file| {
            file.path
                .file_name()
                .unwrap()
                .to_string_lossy()
                .into_owned()
        })
        .collect();
    names.sort();
    assert_eq!(
        names,
        vec![
            "parts-page-1.pdf",
            "parts-page-2.pdf",
            "parts-page-3.pdf",
            "parts-page-4.pdf"
        ]
    );
    for (index, expected) in [200.0f32, 210.0, 220.0, 230.0].into_iter().enumerate() {
        let path = out.join(format!("parts-page-{}.pdf", index + 1));
        let doc = Document::load(&path).unwrap();
        assert_eq!(page_widths(&doc), vec![expected]);
    }
    assert_eq!(std::fs::read(&source).unwrap(), source_bytes);

    set_split_choice(&mut state, SplitChoice::Ranges);
    state.pdf_tools.split_ranges = TextEdit::new("1-2, 4");
    set_output(&mut state, &out, "ranges.pdf");
    let result = run_export(&mut state);
    assert_eq!(result.headline, "Split into 2 PDFs");
    let first = out.join("ranges-pages-1-2.pdf");
    let second = out.join("ranges-page-4.pdf");
    assert_eq!(
        page_widths(&Document::load(&first).unwrap()),
        vec![200.0, 210.0]
    );
    assert_eq!(page_widths(&Document::load(&second).unwrap()), vec![230.0]);
    assert_eq!(std::fs::read(&source).unwrap(), source_bytes);

    let merge_a = dir.write("a.pdf", &widths_pdf(&[200.0, 220.0], 0));
    let merge_b = dir.write("b.pdf", &widths_pdf(&[210.0, 230.0], 0));
    let a_bytes = std::fs::read(&merge_a).unwrap();
    let b_bytes = std::fs::read(&merge_b).unwrap();
    select_tool(&mut state, PdfToolKind::Merge);
    add_merge_path(&mut state, merge_a.clone(), "a".to_owned(), false);
    add_merge_path(&mut state, merge_b.clone(), "b".to_owned(), false);
    let inspected = pump_until(&mut state, |s| {
        s.pdf_tools.merge_sources.len() == 2
            && s.pdf_tools
                .merge_sources
                .iter()
                .all(|source| source.inspection.is_some() && !source.loading)
    });
    assert!(inspected, "merge inspections timed out");
    set_output(&mut state, &out, "merged.pdf");
    let result = run_export(&mut state);
    assert_eq!(result.headline, "Merged 2 PDFs");
    let merged = success_output(result);
    assert_eq!(
        page_widths(&Document::load(&merged).unwrap()),
        vec![200.0, 220.0, 210.0, 230.0]
    );
    assert_eq!(std::fs::read(&merge_a).unwrap(), a_bytes);
    assert_eq!(std::fs::read(&merge_b).unwrap(), b_bytes);

    let existing = out.join("existing.pdf");
    std::fs::write(&existing, b"KEEP EXISTING").unwrap();
    select_tool(&mut state, PdfToolKind::Pages);
    toggle_page(&mut state, 0);
    set_output(&mut state, &out, "existing.pdf");
    export_clicked(&mut state);
    assert!(
        state.pdf_tools.running.is_none(),
        "existing output must not be replaced without confirmation"
    );
    assert!(state.pdf_tools.overwrite_pending.is_some());
    assert_eq!(std::fs::read(&existing).unwrap(), b"KEEP EXISTING");
    cancel_overwrite(&mut state);
    assert!(state.pdf_tools.overwrite_pending.is_none());
    assert_eq!(std::fs::read(&existing).unwrap(), b"KEEP EXISTING");
    assert!(
        state
            .pdf_tools
            .notice
            .as_ref()
            .is_some_and(|(_, text)| text.contains("Existing files were kept"))
    );

    export_clicked(&mut state);
    assert!(state.pdf_tools.overwrite_pending.is_some());
    confirm_overwrite(&mut state);
    assert!(state.pdf_tools.running.is_some());
    assert!(pump_until(&mut state, |s| s.pdf_tools.running.is_none()));
    let result = state
        .pdf_tools
        .result
        .take()
        .expect("overwritten export result");
    assert_eq!(result.kind, ResultKind::Success);
    let bytes = std::fs::read(&existing).unwrap();
    assert!(bytes.starts_with(b"%PDF-"));
    assert_ne!(bytes, b"KEEP EXISTING");
    assert_eq!(std::fs::read(&source).unwrap(), source_bytes);
}

#[test]
fn pdf_tools_compress_saves_smaller_copy_and_reports_already_compact() {
    let dir = TestDir::new("compress");
    let source = dir.write("big.pdf", &widths_pdf(&[200.0, 210.0], 3000));
    let out = dir.mkdir("out");
    let source_bytes = std::fs::read(&source).unwrap();
    assert!(source_bytes.len() > 100_000);
    let mut state = new_state(&dir, "compress");
    load_source(&mut state, &source);
    select_tool(&mut state, PdfToolKind::Compress);
    set_output(&mut state, &out, "small.pdf");
    let result = run_export(&mut state);
    assert_eq!(result.kind, ResultKind::Success);
    let small = success_output(result);
    let small_bytes = std::fs::read(&small).unwrap();
    assert!(small_bytes.len() < source_bytes.len());
    let doc = Document::load(&small).unwrap();
    assert_eq!(page_widths(&doc), vec![200.0, 210.0]);
    assert_eq!(std::fs::read(&source).unwrap(), source_bytes);

    let cancel = Cancellation::new();
    let compact_source = dir.write("compact.pdf", &modern_compact_pdf());
    let compact_before = std::fs::read(&compact_source).unwrap();
    let notice_out = out.join("compact-out.pdf");
    let notice = execute_export(
        &ExportRequest::Compress {
            input: compact_source.clone(),
            output: notice_out.clone(),
            options: CompressOptions::default(),
        },
        false,
        &cancel,
    )
    .expect("already compact export finishes");
    assert_eq!(notice.kind, ResultKind::Notice);
    assert!(notice.outputs.is_empty());
    assert!(!notice_out.exists(), "no file is written when not smaller");
    assert_eq!(std::fs::read(&compact_source).unwrap(), compact_before);
}

fn modern_compact_pdf() -> Vec<u8> {
    use flate2::Compression;
    use flate2::write::ZlibEncoder;
    use lopdf::SaveOptions;
    use std::io::Write;

    let content = b"BT /F1 12 Tf 20 40 Td (Compact) Tj ET\n";
    let mut encoder = ZlibEncoder::new(Vec::new(), Compression::best());
    encoder.write_all(content).unwrap();
    let compressed_content = encoder.finish().unwrap();
    let mut doc = Document::with_version("1.5");
    let pages_id = doc.new_object_id();
    let font_id = doc.add_object(dictionary! {
        "Type" => "Font",
        "Subtype" => "Type1",
        "BaseFont" => "Helvetica",
        "Encoding" => "WinAnsiEncoding",
    });
    let content_id = doc.add_object(Stream::new(
        dictionary! { "Filter" => "FlateDecode" },
        compressed_content,
    ));
    let page_id = doc.add_object(Object::Dictionary(dictionary! {
        "Type" => "Page",
        "Parent" => Object::Reference(pages_id),
        "MediaBox" => Object::Array(vec![0.into(), 0.into(), 200.into(), 300.into()]),
        "Resources" => Object::Dictionary(dictionary! {
            "Font" => Object::Dictionary(dictionary! { "F1" => Object::Reference(font_id) }),
        }),
        "Contents" => Object::Reference(content_id),
    }));
    doc.objects.insert(
        pages_id,
        Object::Dictionary(dictionary! {
            "Type" => "Pages",
            "Kids" => Object::Array(vec![Object::Reference(page_id)]),
            "Count" => Object::Integer(1),
        }),
    );
    let catalog_id = doc.add_object(Object::Dictionary(dictionary! {
        "Type" => "Catalog",
        "Pages" => Object::Reference(pages_id),
    }));
    doc.trailer.set("Root", Object::Reference(catalog_id));
    let options = SaveOptions::builder()
        .use_object_streams(true)
        .use_xref_streams(true)
        .max_objects_per_stream(200)
        .compression_level(9)
        .build();
    let mut bytes = Vec::new();
    doc.save_with_options(&mut bytes, options).unwrap();
    bytes
}

#[test]
fn pdf_tools_watermark_only_marks_selected_pages() {
    let dir = TestDir::new("watermark");
    let source = dir.write("source.pdf", &widths_pdf(&[200.0, 210.0, 220.0, 230.0], 0));
    let out = dir.mkdir("out");
    let source_bytes = std::fs::read(&source).unwrap();
    let mut state = new_state(&dir, "watermark");
    load_source(&mut state, &source);
    select_tool(&mut state, PdfToolKind::Watermark);
    toggle_page(&mut state, 0);
    toggle_page(&mut state, 2);
    set_watermark_scope(&mut state, WatermarkScope::Selected);
    state.pdf_tools.watermark_text = TextEdit::new("CONFIDENTIAL");
    set_output(&mut state, &out, "marked.pdf");
    let result = run_export(&mut state);
    assert_eq!(result.headline, "Watermark added");
    let marked = success_output(result);
    let doc = Document::load(&marked).unwrap();
    assert_eq!(page_widths(&doc), vec![200.0, 210.0, 220.0, 230.0]);
    for page in 0..4u32 {
        let marked_page = page_has_resource(&doc, page, b"ExtGState", b"WmGS")
            && page_has_resource(&doc, page, b"Font", b"WmFont");
        assert_eq!(
            marked_page,
            page == 0 || page == 2,
            "watermark presence must follow the selected pages (page {})",
            page + 1
        );
    }
    assert_eq!(std::fs::read(&source).unwrap(), source_bytes);
}

#[test]
fn pdf_tools_signature_image_and_drawn_ink_export_visual_marks() {
    let dir = TestDir::new("signatures");
    let source = dir.write("source.pdf", &widths_pdf(&[300.0, 320.0], 0));
    let out = dir.mkdir("out");
    let source_bytes = std::fs::read(&source).unwrap();
    let signature_png = dir.write(
        "signature.png",
        &png_bytes(96, 48, |x, y| {
            if x > 10 && x < 86 && (y == 24 || (x + y) % 11 == 0) {
                [20, 30, 80, 255]
            } else {
                [255, 255, 255, 255]
            }
        }),
    );
    let png_bytes_before = std::fs::read(&signature_png).unwrap();
    let mut state = new_state(&dir, "signatures");
    load_source(&mut state, &source);
    select_tool(&mut state, PdfToolKind::Signature);

    choose_signature_image(&mut state, signature_png.clone());
    assert!(
        pump_until(&mut state, |s| {
            !s.pdf_tools.signature_loading && s.pdf_tools.signature_bytes.is_some()
        }),
        "signature image decode timed out"
    );
    assert!(state.pdf_tools.signature_error.is_none());
    assert!(state.pdf_tools.signature_preview.is_some());
    state.pdf_tools.signature_scope = SignatureScope::Selected;
    state.pdf_tools.selected_pages = BTreeSet::from([0]);
    state.pdf_tools.signature_anchor = StampAnchor::TopLeft;
    set_output(&mut state, &out, "signed-image.pdf");
    let result = run_export(&mut state);
    assert_eq!(result.headline, "Signature placed");
    let signed_image = success_output(result);
    let doc = Document::load(&signed_image).unwrap();
    assert!(page_has_resource(&doc, 0, b"XObject", b"SigImg"));
    assert!(!page_has_resource(&doc, 1, b"XObject", b"SigImg"));
    assert_eq!(std::fs::read(&source).unwrap(), source_bytes);
    assert_eq!(std::fs::read(&signature_png).unwrap(), png_bytes_before);

    state.pdf_tools.signature_mode = SignatureMode::Draw;
    state.pdf_tools.signature_raw_paths = vec![vec![[0.1, 0.5], [0.4, 0.2], [0.8, 0.7]]];
    state.pdf_tools.signature_pad_aspect = 2.6;
    state.pdf_tools.signature_ink_color = SignatureInkColor::Blue;
    state.pdf_tools.signature_anchor = StampAnchor::BottomRight;
    state.pdf_tools.signature_scope = SignatureScope::All;
    set_output(&mut state, &out, "signed-ink.pdf");
    let result = run_export(&mut state);
    assert_eq!(result.headline, "Signature placed");
    assert!(result.detail.contains("Drawn signature"));
    let signed_ink = success_output(result);
    let doc = Document::load(&signed_ink).unwrap();
    assert!(page_has_resource(&doc, 0, b"XObject", b"SigInk"));
    assert!(page_has_resource(&doc, 1, b"XObject", b"SigInk"));
    assert_eq!(std::fs::read(&source).unwrap(), source_bytes);

    let broken = dir.write("broken.png", b"not an image");
    choose_signature_image(&mut state, broken);
    assert!(pump_until(&mut state, |s| {
        !s.pdf_tools.signature_loading && s.pdf_tools.signature_error.is_some()
    }));
    state.pdf_tools.signature_mode = SignatureMode::Image;
    set_output(&mut state, &out, "broken.pdf");
    export_clicked(&mut state);
    assert!(state.pdf_tools.running.is_none());
    assert!(!out.join("broken.pdf").exists());
}

#[test]
fn pdf_tools_images_build_pdf_with_chosen_page_fit() {
    let dir = TestDir::new("images");
    let out = dir.mkdir("out");
    let first = dir.write(
        "first.png",
        &png_bytes(120, 80, |x, y| {
            if (x / 20 + y / 20) % 2 == 0 {
                [20, 60, 140, 255]
            } else {
                [240, 240, 240, 255]
            }
        }),
    );
    let second = dir.write(
        "second.png",
        &png_bytes(60, 90, |x, _| [x as u8 * 3, 40, 180, 160]),
    );
    let first_bytes = std::fs::read(&first).unwrap();
    let second_bytes = std::fs::read(&second).unwrap();
    let mut state = new_state(&dir, "images");
    state.pdf_tools.images.push(ImageEntry {
        path: first.clone(),
        state: ImageEntryState::Pending,
    });
    state.pdf_tools.images.push(ImageEntry {
        path: second.clone(),
        state: ImageEntryState::Pending,
    });
    select_tool(&mut state, PdfToolKind::Images);
    start_images_load(&mut state);
    assert!(
        pump_until(&mut state, |s| {
            !s.pdf_tools.images_loading
                && s.pdf_tools
                    .images
                    .iter()
                    .all(|entry| matches!(entry.state, ImageEntryState::Ready { .. }))
        }),
        "image loading timed out"
    );
    match &state.pdf_tools.images[0].state {
        ImageEntryState::Ready {
            display_width,
            display_height,
            preview,
            ..
        } => {
            assert_eq!((*display_width, *display_height), (120, 80));
            assert!(preview.width > 0 && preview.height > 0);
        }
        other => panic!(
            "image entry should be ready: {}",
            matches!(other, ImageEntryState::Failed(_))
        ),
    }
    state.pdf_tools.images_fit = ImagePageFit::A4;
    state.pdf_tools.images_margin_pt = 24.0;
    set_output(&mut state, &out, "album.pdf");
    let result = run_export(&mut state);
    assert_eq!(result.headline, "Created PDF from 2 images");
    let album = success_output(result);
    let doc = Document::load(&album).unwrap();
    let sizes = page_sizes(&doc);
    assert_eq!(sizes.len(), 2);
    // Landscape images get a landscape A4 sheet; portrait images keep portrait.
    assert!(
        (sizes[0].0 - 841.89).abs() < 1.0,
        "A4 landscape width {}",
        sizes[0].0
    );
    assert!(
        (sizes[0].1 - 595.28).abs() < 1.0,
        "A4 landscape height {}",
        sizes[0].1
    );
    assert!(
        (sizes[1].0 - 595.28).abs() < 1.0,
        "A4 portrait width {}",
        sizes[1].0
    );
    assert!(
        (sizes[1].1 - 841.89).abs() < 1.0,
        "A4 portrait height {}",
        sizes[1].1
    );
    assert_eq!(std::fs::read(&first).unwrap(), first_bytes);
    assert_eq!(std::fs::read(&second).unwrap(), second_bytes);

    state.pdf_tools.images_fit = ImagePageFit::ImageSize;
    state.pdf_tools.images_dpi = 72.0;
    set_output(&mut state, &out, "original.pdf");
    let result = run_export(&mut state);
    let original = success_output(result);
    let sizes = page_sizes(&Document::load(&original).unwrap());
    assert_eq!(sizes.len(), 2);
    assert!((sizes[0].0 - 120.0).abs() < 1.0 && (sizes[0].1 - 80.0).abs() < 1.0);
    assert!((sizes[1].0 - 60.0).abs() < 1.0 && (sizes[1].1 - 90.0).abs() < 1.0);
}

#[test]
fn pdf_tools_password_encrypts_copy_without_logging_or_retaining_secret() {
    let dir = TestDir::new("password");
    let source = dir.write("source.pdf", &widths_pdf(&[200.0, 210.0, 220.0], 0));
    let out = dir.mkdir("out");
    let source_bytes = std::fs::read(&source).unwrap();
    let mut state = new_state(&dir, "password");
    load_source(&mut state, &source);
    select_tool(&mut state, PdfToolKind::Password);
    const SECRET: &str = "s3cret-Zebra-91";

    state.pdf_tools.password = TextEdit::new(SECRET);
    state.pdf_tools.password_confirm = TextEdit::new("different");
    set_output(&mut state, &out, "locked.pdf");
    export_clicked(&mut state);
    assert!(state.pdf_tools.running.is_none());
    assert!(!out.join("locked.pdf").exists());
    assert!(!state.status.contains(SECRET));
    let plan = plan_export(&state.pdf_tools, true);
    assert!(plan.errors.iter().all(|error| !error.contains(SECRET)));
    assert!(!plan.fingerprint.contains(SECRET));

    state.pdf_tools.password_confirm = TextEdit::new(SECRET);
    state.pdf_tools.password_encryption = PdfEncryption::Aes256;
    let result = run_export(&mut state);
    assert_eq!(result.headline, "Password-protected copy saved");
    assert!(result.detail.contains("AES-256"));
    assert!(!result.detail.contains(SECRET));
    assert!(!result.headline.contains(SECRET));
    let locked = success_output(result);
    assert_eq!(locked.file_name().unwrap().to_string_lossy(), "locked.pdf");
    assert!(
        state.pdf_tools.password.text.is_empty(),
        "password cleared after success"
    );
    assert!(state.pdf_tools.password_confirm.text.is_empty());
    assert!(!state.status.contains(SECRET));
    assert!(!state.pdf_tools.output_name.text.contains(SECRET));

    let decrypted = Document::load_with_options(&locked, lopdf::LoadOptions::with_password(SECRET))
        .expect("correct password opens the copy");
    assert_eq!(page_widths(&decrypted), vec![200.0, 210.0, 220.0]);
    assert!(
        Document::load_with_options(&locked, lopdf::LoadOptions::with_password("wrong")).is_err()
    );
    let inspected = inspect_pdf(&locked).unwrap();
    assert!(inspected.encrypted);
    assert!(inspected.blocking_error().is_some());
    assert_eq!(std::fs::read(&source).unwrap(), source_bytes);
    assert_eq!(
        std::fs::read(&locked)
            .unwrap()
            .windows(SECRET.len())
            .any(|w| w == SECRET.as_bytes()),
        false
    );
}

#[test]
fn pdf_tools_cancellation_sets_notice_without_writing() {
    let dir = TestDir::new("cancel");
    let mut state = new_state(&dir, "cancel");
    state.pdf_tools.open = true;
    let out = dir.mkdir("out");
    set_output(&mut state, &out, "cancelled.pdf");
    state.pdf_tools.running = Some(RunningExport {
        id: 7,
        label: "Extract 1 page".to_owned(),
        fingerprint: "fp-cancel".to_owned(),
        cancellation: Cancellation::new(),
    });
    let cancellation = Cancellation::new();
    cancellation.cancel();
    state
        .pdf_tools
        .export_results
        .request((7u64, Err(PdfToolError::Cancelled)), |(id, result)| {
            (id, result)
        });
    assert!(pump_until(&mut state, |s| s.pdf_tools.running.is_none()));
    let (changed, _scroll) = poll_pdf_tools_core(&mut state);
    assert!(!changed, "already applied result is not replayed");
    assert!(state.pdf_tools.result.is_none());
    let (fingerprint, notice) = state.pdf_tools.notice.as_ref().expect("cancel notice");
    assert_eq!(fingerprint, "fp-cancel");
    assert!(notice.contains("cancelled") && notice.contains("Nothing was written"));
    assert!(state.status.contains("cancelled"));
    assert!(!out.join("cancelled.pdf").exists());
}

#[test]
fn pdf_tools_library_picker_exports_a_copy_without_changing_library_records() {
    let dir = TestDir::new("library");
    let db = dir.db("library");
    let pdf_path = dir.write("paper.pdf", &widths_pdf(&[200.0, 210.0], 0));
    let source_bytes = std::fs::read(&pdf_path).unwrap();
    let library = {
        let store = Store::open(&db).unwrap();
        store.ensure_library("My Library").unwrap()
    };
    let mut parent = Item::new(library, ItemKind::JournalArticle);
    parent.set_field("title", "Paper").unwrap();
    let parent_id = parent.id;
    let mut attachment_item = Item::new(library, ItemKind::Attachment);
    attachment_item.set_field("title", "Paper PDF").unwrap();
    let attachment_item_id = attachment_item.id;
    {
        let mut store = Store::open(&db).unwrap();
        store.upsert_item(&parent).unwrap();
        store.upsert_item(&attachment_item).unwrap();
        store
            .add_attachment(&Attachment {
                id: studium_core::AttachmentId::new(),
                item_id: attachment_item_id,
                parent_item_id: Some(parent_id),
                link_mode: studium_core::AttachmentLinkMode::ImportedFile,
                content_type: "application/pdf".into(),
                path: pdf_path.to_string_lossy().into_owned(),
                content_hash: None,
                title: "Paper PDF".into(),
            })
            .unwrap();
    }
    let mut state = State::with_db(&db);
    state.items = vec![parent, attachment_item];
    open_pdf_tools(&mut state);
    assert_eq!(state.pdf_tools.library_pdfs.len(), 1);
    assert_eq!(state.pdf_tools.library_pdfs[0].title, "Paper PDF");
    toggle_picker(&mut state, PickerTarget::Source);
    assert_eq!(state.pdf_tools.picker_target, Some(PickerTarget::Source));
    pick_library_pdf(&mut state, 0);
    assert!(pump_until(&mut state, |s| s
        .pdf_tools
        .source_ready()
        .is_some()));
    assert!(state.pdf_tools.active_source().unwrap().from_library);
    toggle_page(&mut state, 0);
    let out = dir.mkdir("out");
    set_output(&mut state, &out, "paper-extract.pdf");
    let result = run_export(&mut state);
    let exported = success_output(result);
    assert_eq!(exported, out.join("paper-extract.pdf"));
    assert_eq!(
        page_widths(&Document::load(&exported).unwrap()),
        vec![200.0]
    );
    assert_eq!(std::fs::read(&pdf_path).unwrap(), source_bytes);
    assert_eq!(state.items.len(), 2, "export must not import items");
    let store = Store::open(&db).unwrap();
    assert_eq!(store.list_items(100).unwrap().len(), 2);
    let attachments = store.attachments_for_item(parent_id).unwrap();
    assert_eq!(attachments.len(), 1);
    assert_eq!(attachments[0].path, pdf_path.to_string_lossy());
    assert!(
        store
            .annotations_for_attachment(attachment_item_id)
            .unwrap()
            .is_empty()
    );
}

fn ui_frame(rt: &mut Runtime<State>) {
    rt.frame(1.0 / 60.0);
    rt.settle_all();
    rt.frame(0.0);
}

fn has_key(rt: &Runtime<State>, key: &str) -> bool {
    rt.elements()
        .into_iter()
        .any(|element| element.key.as_deref() == Some(key))
}

fn rect_of(rt: &Runtime<State>, key: &str) -> [f32; 4] {
    rt.elements()
        .into_iter()
        .find(|element| element.key.as_deref() == Some(key))
        .unwrap_or_else(|| panic!("missing element {key}"))
        .rect
}

fn element_path(rt: &Runtime<State>, key: &str) -> String {
    rt.elements()
        .into_iter()
        .find(|element| element.key.as_deref() == Some(key))
        .unwrap_or_else(|| panic!("missing element {key}"))
        .path
}

fn element_text_for(rt: &Runtime<State>, key: &str) -> Option<String> {
    rt.elements()
        .into_iter()
        .find(|element| element.key.as_deref() == Some(key))
        .and_then(|element| element.text)
}

fn reminders(rt: &Runtime<State>) -> Vec<String> {
    let mut texts = Vec::new();
    for element in rt.elements() {
        if let Some(text) = element.text {
            texts.push(text);
        }
        if let Some(name) = element.accessible_name {
            texts.push(name);
        }
        if let Some(label) = element.label {
            texts.push(label);
        }
    }
    texts
}

fn ui_state(
    dir: &TestDir,
    name: &str,
    layout: LayoutPreset,
    dark: bool,
) -> (State, PathBuf, PathBuf) {
    let source = dir.write(
        &format!("{name}-paper.pdf"),
        &widths_pdf(&[300.0, 310.0, 320.0, 330.0], 0),
    );
    let out = dir.mkdir(&format!("out-{name}"));
    let mut state = new_state(dir, name);
    state.layout = layout;
    state.theme_override = Some(dark);
    state.pdf_tools.open = true;
    state.pdf_tools.sources.push(ToolSource {
        path: source.clone(),
        label: "paper".to_owned(),
        from_library: false,
        loading: false,
        inspection: Some(inspection(4, 4096)),
        inspection_error: None,
    });
    state.pdf_tools.active_source = Some(0);
    state.pdf_tools.reorder = (0..4).collect();
    state.pdf_tools.output_dir = Some(out.clone());
    state.pdf_tools.output_dir_user_set = true;
    sync_default_output_name(&mut state);
    (state, source, out)
}

fn pump_runtime(rt: &mut Runtime<State>) {
    let start = Instant::now();
    loop {
        rt.update(|state, _tx| {
            poll_pdf_tools_core(state);
        });
        if rt.state.pdf_tools.running.is_none() {
            break;
        }
        if start.elapsed() > Duration::from_secs(15) {
            panic!("UI export worker timed out");
        }
        std::thread::sleep(Duration::from_millis(4));
    }
    ui_frame(rt);
}

#[test]
fn pdf_tools_entry_tab_and_menu_open_the_native_section() {
    let dir = TestDir::new("ui-entry");
    let state = new_state(&dir, "entry");
    let mut rt = Runtime::new(state, view, (1180.0, 760.0), Env::new(true, 1.0));
    rt.frame(0.0);
    rt.settle_all();
    rt.frame(0.0);
    assert!(has_key(&rt, "tab-pdf-tools"));
    rt.click("tab-pdf-tools");
    ui_frame(&mut rt);
    assert!(rt.state.pdf_tools.open);
    assert!(has_key(&rt, "pdf-tools"));
    assert!(has_key(&rt, "pdf-tools-title"));
    assert!(has_key(&rt, "pdf-tool-banner"));
    for tool in PdfToolKind::ALL {
        assert!(
            has_key(&rt, &format!("pdf-tool-{}", tool.key())),
            "missing tool tab {}",
            tool.key()
        );
    }
    assert!(has_key(&rt, "pdf-empty-choose-file"));
    assert!(has_key(&rt, "pdf-empty-library"));
    rt.click("pdf-tool-compress");
    ui_frame(&mut rt);
    assert_eq!(rt.state.pdf_tools.tool, PdfToolKind::Compress);
    assert!(has_key(&rt, "pdf-compress-lossless"));

    let definitions = menu_definitions();
    assert!(definitions.iter().any(|(_, _, items)| {
        items
            .iter()
            .any(|(command, label)| *command == "tools-pdf" && *label == "PDF Tools")
    }));
    assert!(menu_command_enabled(&rt.state, "tools-pdf"));
    assert!(menu_command_enabled(&rt.state, "file-close-tab"));
    assert!(!menu_command_enabled(&rt.state, "edit-select-all"));
    assert!(!menu_command_enabled(&rt.state, "edit-copy-citation"));
    assert!(!menu_command_enabled(&rt.state, "view-trash"));
    rt.update(|state, _tx| {
        state.pdf_tools.password = TextEdit::new("stale-secret");
        state.pdf_tools.password_confirm = TextEdit::new("stale-secret");
        state.pdf_tools.notice = Some(("stale-fp".to_owned(), "Old notice".to_owned()));
        state.pdf_tools.output_name = TextEdit::new("stale.pdf");
    });
    rt.update(|state, _tx| close_pdf_tools(state));
    ui_frame(&mut rt);
    assert!(!rt.state.pdf_tools.open);
    assert!(rt.state.pdf_tools.password.text.is_empty());
    assert!(rt.state.pdf_tools.password_confirm.text.is_empty());
    assert!(rt.state.pdf_tools.notice.is_none());
    assert!(rt.state.pdf_tools.output_name.text.is_empty());
    assert!(rt.state.pdf_tools.sources.is_empty());
    assert_eq!(rt.state.pdf_tools.tool, PdfToolKind::Pages);
    assert!(has_key(&rt, "tab-pdf-tools"));

    rt.click("tab-pdf-tools");
    ui_frame(&mut rt);
    assert!(rt.state.pdf_tools.open);
    assert!(rt.state.pdf_tools.password.text.is_empty());
    rt.click("menu-trigger-0");
    ui_frame(&mut rt);
    assert!(has_key(&rt, "menu-entry-file-close-tab"));
    rt.click("menu-entry-file-close-tab");
    ui_frame(&mut rt);
    assert!(
        !rt.state.pdf_tools.open,
        "File > Close Tab closes PDF Tools"
    );
}

#[test]
fn pdf_tools_layouts_mount_distinct_native_skeletons_in_light_and_dark() {
    let dir = TestDir::new("ui-layouts");
    for layout in LayoutPreset::ALL {
        for dark in [false, true] {
            let name = format!("layout-{}-{dark}", layout.as_pref());
            let (state, _source, _out) = ui_state(&dir, &name, layout, dark);
            let mut rt = Runtime::new(state, view, (1180.0, 760.0), Env::new(dark, 1.0));
            rt.frame(0.0);
            rt.settle_all();
            rt.frame(0.0);
            for key in [
                "pdf-tools",
                "pdf-tools-layout",
                "pdf-tools-index",
                "pdf-tools-title",
                "pdf-source-bar",
                "pdf-page-rail",
                "pdf-preview",
                "pdf-options",
                "pdf-export",
            ] {
                assert!(has_key(&rt, key), "{name} missing {key}");
            }
            let index = rect_of(&rt, "pdf-tools-index");
            let export = rect_of(&rt, "pdf-export");
            match layout {
                LayoutPreset::Marginalia => {
                    assert!(
                        index[2] <= 210.0 && index[3] >= 400.0,
                        "{name} index {index:?}"
                    );
                    let panel = rect_of(&rt, "pdf-export-panel");
                    assert!(panel[0] > 800.0, "{name} export margin {panel:?}");
                    assert!(export[0] > 850.0, "{name} export button {export:?}");
                    assert!(!has_key(&rt, "pdf-export-ledger"));
                    assert!(!has_key(&rt, "pdf-tools-band"));
                }
                LayoutPreset::Register => {
                    assert!(
                        index[2] <= 180.0 && index[3] >= 400.0,
                        "{name} index {index:?}"
                    );
                    let ledger = rect_of(&rt, "pdf-export-ledger");
                    assert!(
                        ledger[2] > 1000.0 && ledger[1] > 300.0 && ledger[3] >= 200.0,
                        "{name} ledger {ledger:?}"
                    );
                    assert!(export[1] > 300.0, "{name} ledger export {export:?}");
                    assert!(!has_key(&rt, "pdf-export-panel"));
                    assert!(!has_key(&rt, "pdf-tools-band"));
                }
                LayoutPreset::Fieldwork => {
                    let band = rect_of(&rt, "pdf-tools-band");
                    assert!(band[1] < 150.0, "{name} band {band:?}");
                    assert!(
                        index[2] > 800.0 && index[3] <= 60.0,
                        "{name} strip {index:?}"
                    );
                    assert!(index[1] > band[1], "{name} strip below band");
                    let panel = rect_of(&rt, "pdf-export-panel");
                    assert!(panel[0] > 800.0, "{name} export margin {panel:?}");
                    assert!(export[0] > 850.0, "{name} export button {export:?}");
                    assert!(!has_key(&rt, "pdf-export-ledger"));
                }
            }
        }
    }
}

#[test]
fn pdf_tools_narrow_and_scaled_layout_stack_without_losing_controls() {
    let dir = TestDir::new("ui-narrow");
    let (state, _source, _out) = ui_state(&dir, "narrow", LayoutPreset::Marginalia, false);
    let mut rt = Runtime::new(state, view, (900.0, 800.0), Env::new(false, 1.0));
    rt.frame(0.0);
    rt.settle_all();
    rt.frame(0.0);
    for key in [
        "pdf-tools",
        "pdf-tools-band",
        "pdf-tools-index",
        "pdf-source-bar",
        "pdf-page-rail",
        "pdf-preview",
        "pdf-options",
        "pdf-export-panel",
        "pdf-export",
    ] {
        assert!(has_key(&rt, key), "narrow missing {key}");
    }
    let band = rect_of(&rt, "pdf-tools-band");
    let index = rect_of(&rt, "pdf-tools-index");
    let panel = rect_of(&rt, "pdf-export-panel");
    assert!(
        index[2] > 700.0 && index[3] <= 60.0,
        "narrow strip {index:?}"
    );
    assert!(index[1] > band[1], "strip below narrow header");
    assert!(panel[2] > 700.0, "narrow export panel full width {panel:?}");
    assert!(!has_key(&rt, "pdf-export-ledger"));

    let (state, _source, _out) = ui_state(&dir, "scaled", LayoutPreset::Register, true);
    let mut rt = Runtime::new(state, view, (1180.0, 760.0), Env::new(true, 1.5));
    rt.frame(0.0);
    rt.settle_all();
    rt.frame(0.0);
    for key in [
        "pdf-tools",
        "pdf-tools-index",
        "pdf-export-ledger",
        "pdf-export",
    ] {
        assert!(has_key(&rt, key), "scaled missing {key}");
    }
}

#[test]
fn pdf_tools_workspaces_drive_options_drag_ink_and_secure_password_fields() {
    let dir = TestDir::new("ui-workspaces");
    let (mut state, source, out) = ui_state(&dir, "workspaces", LayoutPreset::Marginalia, false);
    state.pdf_tools.output_dir = Some(out.clone());
    let source_bytes = std::fs::read(&source).unwrap();
    let mut rt = Runtime::new(state, view, (1400.0, 2200.0), Env::new(false, 1.0));
    rt.frame(0.0);
    rt.settle_all();
    rt.frame(0.0);

    for key in [
        "pdf-pages-action-extract",
        "pdf-pages-action-delete",
        "pdf-pages-action-reorder",
        "pdf-pages-action-caption",
        "pdf-page-row-0",
        "pdf-page-row-3",
        "pdf-page-select-1",
    ] {
        assert!(has_key(&rt, key), "pages missing {key}");
    }
    rt.click("pdf-pages-action-delete");
    ui_frame(&mut rt);
    assert_eq!(rt.state.pdf_tools.pages_action, PagesAction::Delete);
    rt.click("pdf-pages-action-extract");
    ui_frame(&mut rt);
    rt.click("pdf-page-select-1");
    ui_frame(&mut rt);
    assert!(rt.state.pdf_tools.selected_pages.contains(&1));
    rt.click("pdf-select-clear");
    ui_frame(&mut rt);
    assert!(rt.state.pdf_tools.selected_pages.is_empty());

    rt.click("pdf-tool-split");
    ui_frame(&mut rt);
    assert!(has_key(&rt, "pdf-split-every"));
    assert!(has_key(&rt, "pdf-split-ranges"));
    assert!(!has_key(&rt, "pdf-split-range-input"));
    rt.click("pdf-split-ranges");
    ui_frame(&mut rt);
    assert_eq!(rt.state.pdf_tools.split_choice, SplitChoice::Ranges);
    assert!(has_key(&rt, "pdf-split-range-input"));

    rt.click("pdf-tool-merge");
    ui_frame(&mut rt);
    assert!(has_key(&rt, "pdf-merge-empty"));
    assert!(has_key(&rt, "pdf-merge-add-file"));
    assert!(has_key(&rt, "pdf-merge-from-library"));

    rt.click("pdf-tool-compress");
    ui_frame(&mut rt);
    assert!(has_key(&rt, "pdf-compress-lossless"));
    assert!(has_key(&rt, "pdf-compress-images"));
    assert!(!has_key(&rt, "pdf-compress-edge-1600"));
    rt.click("pdf-compress-images");
    ui_frame(&mut rt);
    assert!(rt.state.pdf_tools.compress_reduce_images);
    for key in [
        "pdf-compress-edge-1600",
        "pdf-compress-edge-2200",
        "pdf-compress-edge-3200",
        "pdf-compress-quality-70",
        "pdf-compress-quality-82",
        "pdf-compress-quality-92",
    ] {
        assert!(has_key(&rt, key), "compress missing {key}");
    }

    rt.click("pdf-tool-watermark");
    ui_frame(&mut rt);
    for key in [
        "pdf-watermark-text",
        "pdf-watermark-size-36",
        "pdf-watermark-size-52",
        "pdf-watermark-size-80",
        "pdf-watermark-opacity-10",
        "pdf-watermark-opacity-14",
        "pdf-watermark-opacity-24",
        "pdf-watermark-angle-45",
        "pdf-watermark-angle-0",
        "pdf-watermark-angle-neg45",
        "pdf-watermark-scope-all",
        "pdf-watermark-scope-selected",
    ] {
        assert!(has_key(&rt, key), "watermark missing {key}");
    }
    rt.click("pdf-watermark-size-80");
    rt.click("pdf-watermark-opacity-24");
    rt.click("pdf-watermark-angle-0");
    rt.click("pdf-watermark-scope-selected");
    ui_frame(&mut rt);
    assert_eq!(rt.state.pdf_tools.watermark_size_pt, 80.0);
    assert_eq!(rt.state.pdf_tools.watermark_opacity, 0.24);
    assert_eq!(rt.state.pdf_tools.watermark_angle_deg, 0.0);
    assert_eq!(rt.state.pdf_tools.watermark_scope, WatermarkScope::Selected);

    rt.click("pdf-tool-signature");
    ui_frame(&mut rt);
    assert!(has_key(&rt, "pdf-signature-mode-image"));
    assert!(has_key(&rt, "pdf-signature-mode-draw"));
    assert!(has_key(&rt, "pdf-signature-choose-image"));
    assert!(!has_key(&rt, "pdf-signature-pad"));
    rt.click("pdf-signature-mode-draw");
    ui_frame(&mut rt);
    assert!(has_key(&rt, "pdf-signature-pad"));
    assert!(has_key(&rt, "pdf-signature-clear"));
    assert!(has_key(&rt, "pdf-signature-anchor-grid"));
    for anchor in StampAnchor::ALL {
        assert!(
            has_key(
                &rt,
                &format!("pdf-signature-anchor-{}", anchor_slug(anchor))
            ),
            "missing anchor {}",
            anchor_slug(anchor)
        );
    }
    rt.click("pdf-signature-anchor-bottom-center");
    rt.click("pdf-signature-ink-blue");
    ui_frame(&mut rt);
    assert_eq!(
        rt.state.pdf_tools.signature_anchor,
        StampAnchor::BottomCenter
    );
    assert_eq!(
        rt.state.pdf_tools.signature_ink_color,
        SignatureInkColor::Blue
    );
    let pad = rect_of(&rt, "pdf-signature-pad");
    let x0 = pad[0] + pad[2] * 0.2;
    let y0 = pad[1] + pad[3] * 0.55;
    let x1 = pad[0] + pad[2] * 0.75;
    let y1 = pad[1] + pad[3] * 0.35;
    rt.pointer_move(x0, y0);
    rt.pointer_down(x0, y0);
    rt.frame(1.0 / 60.0);
    for step in 1..=5 {
        let f = step as f32 / 5.0;
        rt.pointer_move(x0 + (x1 - x0) * f, y0 + (y1 - y0) * f);
        rt.frame(1.0 / 60.0);
    }
    rt.pointer_up(x1, y1);
    ui_frame(&mut rt);
    assert!(
        !rt.state.pdf_tools.signature_raw_paths.is_empty(),
        "dragging the pad should draw ink"
    );
    assert!(rt.state.pdf_tools.signature_raw_paths[0].len() >= 2);
    rt.click("pdf-signature-clear");
    ui_frame(&mut rt);
    assert!(rt.state.pdf_tools.signature_raw_paths.is_empty());

    rt.click("pdf-tool-images");
    ui_frame(&mut rt);
    assert!(has_key(&rt, "pdf-images-add"));
    assert!(has_key(&rt, "pdf-images-empty"));

    rt.click("pdf-tool-password");
    ui_frame(&mut rt);
    for key in [
        "pdf-password-input",
        "pdf-password-confirm",
        "pdf-password-encryption",
        "pdf-password-aes256",
        "pdf-password-aes128",
    ] {
        assert!(has_key(&rt, key), "password missing {key}");
    }
    let password_path = element_path(&rt, "pdf-password-input");
    let confirm_path = element_path(&rt, "pdf-password-confirm");
    assert!(rt.element_is_secure(&password_path));
    assert!(rt.element_is_secure(&confirm_path));
    const SECRET: &str = "s3cret-Zebra-91";
    rt.click("pdf-password-input");
    ui_frame(&mut rt);
    rt.key(KeyEvent {
        key: Key::Text(SECRET.to_owned()),
        mods: Default::default(),
    });
    ui_frame(&mut rt);
    assert_eq!(rt.state.pdf_tools.password.text, SECRET);
    assert_eq!(element_text_for(&rt, "pdf-password-input"), None);
    rt.click("pdf-password-confirm");
    ui_frame(&mut rt);
    rt.key(KeyEvent {
        key: Key::Text(SECRET.to_owned()),
        mods: Default::default(),
    });
    ui_frame(&mut rt);
    assert_eq!(rt.state.pdf_tools.password_confirm.text, SECRET);
    assert_eq!(element_text_for(&rt, "pdf-password-confirm"), None);
    assert!(
        reminders(&rt).iter().all(|value| !value.contains(SECRET)),
        "secure password must not appear in element text or labels"
    );
    assert!(!rt.state.status.contains(SECRET));

    rt.click("pdf-export");
    ui_frame(&mut rt);
    assert!(rt.state.pdf_tools.running.is_some());
    pump_runtime(&mut rt);
    let result = rt
        .state
        .pdf_tools
        .result
        .as_ref()
        .expect("password result view");
    assert_eq!(result.kind, ResultKind::Success);
    assert!(has_key(&rt, "pdf-result"));
    assert!(has_key(&rt, "pdf-result-title"));
    assert!(has_key(&rt, "pdf-result-file-0"));
    assert!(
        !has_key(&rt, "pdf-error"),
        "successful export must not keep a red validation error after the password clears"
    );
    assert!(has_key(&rt, "pdf-password-cleared-hint"));
    assert!(rt.state.pdf_tools.password.text.is_empty());
    assert!(rt.state.pdf_tools.password_confirm.text.is_empty());
    assert!(reminders(&rt).iter().all(|value| !value.contains(SECRET)));
    // Typing again after the cleared state brings validation back when it is needed.
    rt.click("pdf-password-input");
    ui_frame(&mut rt);
    rt.key(KeyEvent {
        key: Key::Text("x".to_owned()),
        mods: Default::default(),
    });
    ui_frame(&mut rt);
    assert!(has_key(&rt, "pdf-error"));
    assert!(!has_key(&rt, "pdf-password-cleared-hint"));
    assert!(reminders(&rt).iter().all(|value| !value.contains(SECRET)));
    let protected = out.join("workspaces-paper-protected.pdf");
    assert!(protected.is_file(), "expected {}", protected.display());
    let doc = Document::load_with_options(&protected, lopdf::LoadOptions::with_password(SECRET))
        .expect("exported copy opens with the typed password");
    assert_eq!(page_widths(&doc), vec![300.0, 310.0, 320.0, 330.0]);
    assert_eq!(std::fs::read(&source).unwrap(), source_bytes);
}

#[test]
fn pdf_tools_overwrite_modal_autofocus_escape_cancel_and_confirm() {
    let dir = TestDir::new("ui-overwrite");
    let (mut state, source, out) = ui_state(&dir, "overwrite", LayoutPreset::Register, true);
    state.pdf_tools.selected_pages = BTreeSet::from([0]);
    state.pdf_tools.output_name = TextEdit::new("existing.pdf");
    let existing = out.join("existing.pdf");
    std::fs::write(&existing, b"KEEP EXISTING").unwrap();
    let source_bytes = std::fs::read(&source).unwrap();
    let mut rt = Runtime::new(state, view, (1400.0, 1200.0), Env::new(true, 1.0));
    rt.frame(0.0);
    rt.settle_all();
    rt.frame(0.0);

    rt.click("pdf-export");
    ui_frame(&mut rt);
    assert!(rt.state.pdf_tools.running.is_none());
    assert!(rt.state.pdf_tools.overwrite_pending.is_some());
    assert_eq!(std::fs::read(&existing).unwrap(), b"KEEP EXISTING");
    for key in [
        "pdf-overwrite-backdrop",
        "pdf-overwrite-dialog",
        "pdf-overwrite-title",
        "pdf-overwrite-cancel",
        "pdf-overwrite-confirm",
        "pdf-overwrite-file-0",
    ] {
        assert!(has_key(&rt, key), "overwrite modal missing {key}");
    }
    assert_eq!(rt.presented_focus_key(), Some("pdf-overwrite-cancel"));

    rt.key(KeyEvent {
        key: Key::Escape,
        mods: Default::default(),
    });
    ui_frame(&mut rt);
    assert!(rt.state.pdf_tools.overwrite_pending.is_none());
    assert_eq!(std::fs::read(&existing).unwrap(), b"KEEP EXISTING");
    assert!(has_key(&rt, "pdf-notice"));
    assert!(!has_key(&rt, "pdf-overwrite-dialog"));

    rt.click("pdf-export");
    ui_frame(&mut rt);
    assert!(has_key(&rt, "pdf-overwrite-dialog"));
    rt.click("pdf-overwrite-cancel");
    ui_frame(&mut rt);
    assert!(rt.state.pdf_tools.overwrite_pending.is_none());
    assert_eq!(std::fs::read(&existing).unwrap(), b"KEEP EXISTING");
    assert!(has_key(&rt, "pdf-notice"));

    rt.click("pdf-export");
    ui_frame(&mut rt);
    assert!(has_key(&rt, "pdf-overwrite-dialog"));
    rt.click("pdf-overwrite-confirm");
    ui_frame(&mut rt);
    assert!(rt.state.pdf_tools.running.is_some());
    pump_runtime(&mut rt);
    assert!(!has_key(&rt, "pdf-overwrite-dialog"));
    assert!(has_key(&rt, "pdf-result"));
    assert!(has_key(&rt, "pdf-result-title"));
    assert!(has_key(&rt, "pdf-result-file-0"));
    let bytes = std::fs::read(&existing).unwrap();
    assert!(bytes.starts_with(b"%PDF-"));
    assert_ne!(bytes, b"KEEP EXISTING");
    assert_eq!(std::fs::read(&source).unwrap(), source_bytes);
}

#[test]
fn pdf_tools_commit_rolls_back_on_cancellation_and_error() {
    let dir = TestDir::new("commit-rollback");
    let out = dir.mkdir("out");
    let one = out.join("one.pdf");
    let two = out.join("two.pdf");
    let three = out.join("three.pdf");
    std::fs::write(&one, b"ORIGINAL ONE").unwrap();
    std::fs::write(&two, b"ORIGINAL TWO").unwrap();
    let prepared = || {
        vec![
            PreparedOutput {
                path: one.clone(),
                label: "One".to_owned(),
                bytes: b"NEW ONE".to_vec(),
            },
            PreparedOutput {
                path: two.clone(),
                label: "Two".to_owned(),
                bytes: b"NEW TWO".to_vec(),
            },
            PreparedOutput {
                path: three.clone(),
                label: "Three".to_owned(),
                bytes: b"NEW THREE".to_vec(),
            },
        ]
    };
    let cancel = Cancellation::new();
    let result = write_prepared_outputs_impl(prepared(), &[], true, &cancel, |index| {
        if index == 0 {
            cancel.cancel();
        }
    });
    assert!(matches!(result, Err(PdfToolError::Cancelled)));
    assert_eq!(std::fs::read(&one).unwrap(), b"ORIGINAL ONE");
    assert_eq!(std::fs::read(&two).unwrap(), b"ORIGINAL TWO");
    assert!(!three.exists());
    let mut names: Vec<String> = std::fs::read_dir(&out)
        .unwrap()
        .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    assert_eq!(names, vec!["one.pdf", "two.pdf"]);

    std::fs::create_dir(&three).unwrap();
    let cancel = Cancellation::new();
    let result = write_prepared_outputs_impl(prepared(), &[], true, &cancel, |_| {});
    assert!(matches!(result, Err(PdfToolError::Io(_))));
    assert_eq!(std::fs::read(&one).unwrap(), b"ORIGINAL ONE");
    assert_eq!(std::fs::read(&two).unwrap(), b"ORIGINAL TWO");
    assert!(three.is_dir());
    let mut names: Vec<String> = std::fs::read_dir(&out)
        .unwrap()
        .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    assert_eq!(names, vec!["one.pdf", "three.pdf", "two.pdf"]);

    let fresh = dir.mkdir("fresh");
    let fresh_one = fresh.join("new-one.pdf");
    let fresh_two = fresh.join("new-two.pdf");
    let blocked = fresh.join("blocked.pdf");
    std::fs::create_dir(&blocked).unwrap();
    let cancel = Cancellation::new();
    let result = write_prepared_outputs_impl(
        vec![
            PreparedOutput {
                path: fresh_one.clone(),
                label: "One".to_owned(),
                bytes: b"NEW ONE".to_vec(),
            },
            PreparedOutput {
                path: fresh_two.clone(),
                label: "Two".to_owned(),
                bytes: b"NEW TWO".to_vec(),
            },
            PreparedOutput {
                path: blocked.clone(),
                label: "Blocked".to_owned(),
                bytes: b"BLOCKED".to_vec(),
            },
        ],
        &[],
        true,
        &cancel,
        |_| {},
    );
    assert!(matches!(result, Err(PdfToolError::Io(_))));
    assert!(!fresh_one.exists());
    assert!(!fresh_two.exists());
    assert!(blocked.is_dir());
    let mut names: Vec<String> = std::fs::read_dir(&fresh)
        .unwrap()
        .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    assert_eq!(names, vec!["blocked.pdf"]);
}

#[test]
fn pdf_tools_long_unicode_output_names_write_successfully() {
    let dir = TestDir::new("unicode-output");
    let out = dir.mkdir("out");
    let name = sanitize_output_name(&"文".repeat(120), "fallback");
    assert!(name.len() <= 114 && name.ends_with(".pdf"));
    let cancel = Cancellation::new();
    let files = write_prepared_outputs(
        vec![PreparedOutput {
            path: out.join(&name),
            label: "Long name".to_owned(),
            bytes: b"%PDF-1.5".to_vec(),
        }],
        &[],
        false,
        &cancel,
    )
    .unwrap();
    assert_eq!(files.len(), 1);
    assert!(files[0].path.is_file());
    assert_eq!(std::fs::read(&files[0].path).unwrap(), b"%PDF-1.5");
}

#[test]
fn pdf_tools_duplicate_images_load_together_and_export() {
    let dir = TestDir::new("duplicate-images");
    let out = dir.mkdir("out");
    let photo = dir.write(
        "photo.png",
        &png_bytes(80, 60, |x, y| {
            if x < 40 {
                [30, 80, 170, 255]
            } else {
                [230, 190, 40, 255]
            }
        }),
    );
    let mut state = new_state(&dir, "duplicate-images");
    state.pdf_tools.images.push(ImageEntry {
        path: photo.clone(),
        state: ImageEntryState::Pending,
    });
    state.pdf_tools.images.push(ImageEntry {
        path: photo.clone(),
        state: ImageEntryState::Pending,
    });
    select_tool(&mut state, PdfToolKind::Images);
    start_images_load(&mut state);
    assert!(
        pump_until(&mut state, |s| {
            !s.pdf_tools.images_loading
                && s.pdf_tools
                    .images
                    .iter()
                    .all(|entry| matches!(entry.state, ImageEntryState::Ready { .. }))
        }),
        "duplicate image rows should both become ready"
    );
    assert_eq!(state.pdf_tools.images.len(), 2);
    set_output(&mut state, &out, "duplicate.pdf");
    let plan = plan_export(&state.pdf_tools, true);
    assert!(plan.errors.is_empty(), "{:?}", plan.errors);
    let result = run_export(&mut state);
    assert_eq!(result.headline, "Created PDF from 2 images");
    let output = success_output(result);
    assert_eq!(Document::load(&output).unwrap().get_pages().len(), 2);
}
