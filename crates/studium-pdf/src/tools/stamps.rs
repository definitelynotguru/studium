//! Text watermarks and visual signature stamps drawn onto new PDF copies.

use super::images::{decode_stamp_image, embed_rgba_xobject};
use super::{
    Cancellation, Document, Object, ObjectId, PdfToolError, ToolResult, append_page_content,
    ensure_version_at_least, insert_page_resource, load_for_edit, page_box, page_rotation,
    save_bytes, validate_pages,
};
use lopdf::{Dictionary, Stream, dictionary};
use std::path::Path;

pub const STAMP_MARGIN_PT: f32 = 24.0;
const INK_STROKE_WIDTH: f32 = 0.013;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StampAnchor {
    TopLeft,
    TopCenter,
    TopRight,
    MiddleLeft,
    Center,
    MiddleRight,
    BottomLeft,
    BottomCenter,
    BottomRight,
}

impl StampAnchor {
    pub const ALL: [StampAnchor; 9] = [
        StampAnchor::TopLeft,
        StampAnchor::TopCenter,
        StampAnchor::TopRight,
        StampAnchor::MiddleLeft,
        StampAnchor::Center,
        StampAnchor::MiddleRight,
        StampAnchor::BottomLeft,
        StampAnchor::BottomCenter,
        StampAnchor::BottomRight,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::TopLeft => "Top left",
            Self::TopCenter => "Top center",
            Self::TopRight => "Top right",
            Self::MiddleLeft => "Middle left",
            Self::Center => "Center",
            Self::MiddleRight => "Middle right",
            Self::BottomLeft => "Bottom left",
            Self::BottomCenter => "Bottom center",
            Self::BottomRight => "Bottom right",
        }
    }
}

/// Placement rectangle in displayed page coordinates, origin top-left, in
/// points. Shared by the PDF writer and the in-app preview so both agree.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct StampRect {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SignaturePlacement {
    pub anchor: StampAnchor,
    pub width_fraction: f32,
}

impl Default for SignaturePlacement {
    fn default() -> Self {
        Self {
            anchor: StampAnchor::BottomRight,
            width_fraction: 0.28,
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct NormalizedInk {
    /// Paths in unit box coordinates, origin bottom-left, y up.
    pub paths: Vec<Vec<[f32; 2]>>,
    /// Width divided by height of the trimmed signature box.
    pub aspect: f32,
}

#[derive(Debug, Clone, PartialEq)]
pub struct WatermarkSpec {
    pub text: String,
    pub size_pt: f32,
    pub opacity: f32,
    pub angle_deg: f32,
    pub color: [f32; 3],
}

impl Default for WatermarkSpec {
    fn default() -> Self {
        Self {
            text: "DRAFT".to_owned(),
            size_pt: 52.0,
            opacity: 0.14,
            angle_deg: 45.0,
            color: [0.35, 0.35, 0.38],
        }
    }
}

pub fn validate_watermark(spec: &WatermarkSpec) -> ToolResult<()> {
    let text = spec.text.trim();
    if text.is_empty() {
        return Err(PdfToolError::InvalidWatermark(
            "Enter watermark text".to_owned(),
        ));
    }
    if text.chars().count() > 160 {
        return Err(PdfToolError::InvalidWatermark(
            "Keep watermark text to 160 characters or fewer".to_owned(),
        ));
    }
    if !spec.size_pt.is_finite() || !(6.0..=200.0).contains(&spec.size_pt) {
        return Err(PdfToolError::InvalidWatermark(
            "Watermark size must be between 6 and 200 points".to_owned(),
        ));
    }
    if !spec.opacity.is_finite() || !(0.02..=1.0).contains(&spec.opacity) {
        return Err(PdfToolError::InvalidWatermark(
            "Watermark opacity must be between 2% and 100%".to_owned(),
        ));
    }
    if !spec.angle_deg.is_finite() || !(-90.0..=90.0).contains(&spec.angle_deg) {
        return Err(PdfToolError::InvalidWatermark(
            "Watermark angle must be between -90 and 90 degrees".to_owned(),
        ));
    }
    if spec
        .color
        .iter()
        .any(|value| !value.is_finite() || !(0.0..=1.0).contains(value))
    {
        return Err(PdfToolError::InvalidWatermark(
            "Watermark color components must be between 0 and 1".to_owned(),
        ));
    }
    for character in text.chars() {
        if win_ansi_byte(character).is_none() {
            return Err(PdfToolError::InvalidWatermark(format!(
                "The watermark font (Helvetica, WinAnsi) cannot draw “{character}”. Use Latin letters, digits and common punctuation."
            )));
        }
    }
    Ok(())
}

fn win_ansi_byte(character: char) -> Option<u8> {
    let code = character as u32;
    if (0x20..=0x7e).contains(&code) {
        return Some(code as u8);
    }
    if (0xa0..=0xff).contains(&code) {
        return Some(code as u8);
    }
    let mapped = match character {
        '€' => 0x80,
        '‚' => 0x82,
        'ƒ' => 0x83,
        '„' => 0x84,
        '…' => 0x85,
        '†' => 0x86,
        '‡' => 0x87,
        'ˆ' => 0x88,
        '‰' => 0x89,
        'Š' => 0x8a,
        '‹' => 0x8b,
        'Œ' => 0x8c,
        'Ž' => 0x8e,
        '‘' => 0x91,
        '’' => 0x92,
        '“' => 0x93,
        '”' => 0x94,
        '•' => 0x95,
        '–' => 0x96,
        '—' => 0x97,
        '˜' => 0x98,
        '™' => 0x99,
        'š' => 0x9a,
        '›' => 0x9b,
        'œ' => 0x9c,
        'ž' => 0x9e,
        'Ÿ' => 0x9f,
        _ => return None,
    };
    Some(mapped)
}

fn encode_win_ansi(text: &str) -> Option<Vec<u8>> {
    text.chars().map(win_ansi_byte).collect()
}

const HELVETICA_WIDTHS: [u16; 95] = [
    278, 278, 355, 556, 556, 889, 667, 191, 333, 333, 389, 584, 278, 333, 278, 278, 556, 556, 556,
    556, 556, 556, 556, 556, 556, 556, 278, 278, 584, 584, 584, 556, 1015, 667, 667, 722, 722, 667,
    611, 778, 722, 278, 500, 667, 556, 833, 722, 778, 667, 778, 722, 667, 611, 722, 667, 944, 667,
    667, 611, 278, 278, 278, 469, 556, 333, 556, 556, 500, 556, 556, 278, 556, 556, 222, 222, 500,
    222, 833, 556, 556, 556, 556, 333, 500, 278, 556, 500, 722, 500, 500, 500, 334, 260, 334, 584,
];

fn helvetica_text_width(text: &str, size_pt: f32) -> f32 {
    let units: u32 = text
        .chars()
        .map(|character| match win_ansi_byte(character) {
            Some(byte) if (0x20..=0x7e).contains(&byte) => {
                HELVETICA_WIDTHS[(byte - 0x20) as usize] as u32
            }
            _ => 556,
        })
        .sum();
    units as f32 / 1000.0 * size_pt
}

fn pdf_literal_string(bytes: &[u8]) -> String {
    let mut output = String::with_capacity(bytes.len() + 8);
    output.push('(');
    for &byte in bytes {
        match byte {
            b'(' | b')' | b'\\' => {
                output.push('\\');
                output.push(byte as char);
            }
            0x20..=0x7e => output.push(byte as char),
            other => output.push_str(&format!("\\{other:03o}")),
        }
    }
    output.push(')');
    output
}

fn format_number(value: f32) -> String {
    let rounded = if value.abs() < 0.000005 { 0.0 } else { value };
    let mut text = format!("{rounded:.5}");
    while text.ends_with('0') {
        text.pop();
    }
    if text.ends_with('.') {
        text.pop();
    }
    if text == "-0" || text.is_empty() {
        "0".to_owned()
    } else {
        text
    }
}

fn format_matrix(matrix: [f32; 6]) -> String {
    matrix
        .iter()
        .map(|value| format_number(*value))
        .collect::<Vec<_>>()
        .join(" ")
}

struct PageFrame {
    llx: f32,
    lly: f32,
    width: f32,
    height: f32,
    display_width: f32,
    display_height: f32,
    rotation: u16,
}

impl PageFrame {
    fn for_page(document: &Document, page_id: ObjectId) -> Self {
        let (llx, lly, urx, ury) = page_box(document, page_id);
        let width = (urx - llx).abs().max(1.0);
        let height = (ury - lly).abs().max(1.0);
        let rotation = page_rotation(document, page_id);
        let (display_width, display_height) = if matches!(rotation, 90 | 270) {
            (height, width)
        } else {
            (width, height)
        };
        Self {
            llx,
            lly,
            width,
            height,
            display_width,
            display_height,
            rotation,
        }
    }

    fn screen_to_user(&self, screen_x: f32, screen_y: f32) -> (f32, f32) {
        let display_y_up = self.display_height - screen_y;
        let (user_x, user_y) = match self.rotation {
            90 => (self.width - display_y_up, screen_x),
            180 => (self.width - screen_x, self.height - display_y_up),
            270 => (display_y_up, self.height - screen_x),
            _ => (screen_x, display_y_up),
        };
        (self.llx + user_x, self.lly + user_y)
    }

    /// Matrix mapping a local coordinate system to page user space. `origin`
    /// and the axis tips are given in displayed page coordinates with origin
    /// at the top-left and y pointing down.
    fn local_matrix(&self, origin: (f32, f32), x_axis: (f32, f32), y_axis: (f32, f32)) -> [f32; 6] {
        let (e, f) = self.screen_to_user(origin.0, origin.1);
        let (ux, uy) = self.screen_to_user(origin.0 + x_axis.0, origin.1 + x_axis.1);
        let (vx, vy) = self.screen_to_user(origin.0 + y_axis.0, origin.1 + y_axis.1);
        [ux - e, uy - f, vx - e, vy - f, e, f]
    }
}

fn stamp_matrix(frame: &PageFrame, rect: StampRect) -> [f32; 6] {
    // A unit square in XObject space maps to the rect; image and form
    // coordinates are bottom-up, so the local origin is the rect's lower-left
    // on screen.
    frame.local_matrix(
        (rect.x, rect.y + rect.height),
        (rect.width, 0.0),
        (0.0, -rect.height),
    )
}

fn page_info_for_frame(frame: &PageFrame) -> super::PageInfo {
    super::PageInfo {
        width_pt: frame.width,
        height_pt: frame.height,
        rotation: frame.rotation,
    }
}

pub fn add_watermark(
    input: &Path,
    pages: &[u32],
    spec: &WatermarkSpec,
    cancel: &Cancellation,
) -> ToolResult<Vec<u8>> {
    cancel.check()?;
    validate_watermark(spec)?;
    let text = spec.text.trim();
    let encoded = encode_win_ansi(text).ok_or_else(|| {
        PdfToolError::InvalidWatermark(
            "The watermark font cannot draw some of these characters".to_owned(),
        )
    })?;
    let mut document = load_for_edit(input)?;
    let ids: Vec<ObjectId> = document.get_pages().into_values().collect();
    let total = ids.len() as u32;
    if total == 0 {
        return Err(PdfToolError::NoPages);
    }
    let pages = validate_pages(pages, total)?;
    let font_id = document.add_object(dictionary! {
        "Type" => "Font",
        "Subtype" => "Type1",
        "BaseFont" => "Helvetica",
        "Encoding" => "WinAnsiEncoding",
    });
    let alpha = format_number(spec.opacity);
    let gs_id = document.add_object(dictionary! {
        "Type" => "ExtGState",
        "ca" => Object::Real(alpha.parse::<f64>().unwrap_or(0.14)),
        "CA" => Object::Real(alpha.parse::<f64>().unwrap_or(0.14)),
        "BM" => "Normal",
    });
    let text_width = helvetica_text_width(text, spec.size_pt);
    let radians = spec.angle_deg.to_radians();
    let (sin, cos) = (radians.sin(), radians.cos());
    let color = format!(
        "{} {} {}",
        format_number(spec.color[0]),
        format_number(spec.color[1]),
        format_number(spec.color[2])
    );
    let literal = pdf_literal_string(&encoded);
    let size = format_number(spec.size_pt);
    let text_x = format_number(-text_width / 2.0);
    let text_y = format_number(-spec.size_pt * 0.35);
    for page in pages {
        cancel.check()?;
        let page_id = ids[page as usize];
        let frame = PageFrame::for_page(&document, page_id);
        let matrix = frame.local_matrix(
            (frame.display_width / 2.0, frame.display_height / 2.0),
            (cos, -sin),
            (-sin, -cos),
        );
        let font_name = insert_page_resource(&mut document, page_id, "Font", "WmFont", font_id)?;
        let gs_name = insert_page_resource(&mut document, page_id, "ExtGState", "WmGS", gs_id)?;
        let font_name = String::from_utf8_lossy(&font_name).into_owned();
        let gs_name = String::from_utf8_lossy(&gs_name).into_owned();
        let content = format!(
            "\nq\n{} cm\n/{} gs\n{} rg\nBT\n/{} {} Tf\n1 0 0 1 {} {} Tm\n{} Tj\nET\nQ\n",
            format_matrix(matrix),
            gs_name,
            color,
            font_name,
            size,
            text_x,
            text_y,
            literal
        );
        append_page_content(&mut document, page_id, content.into_bytes())?;
    }
    ensure_version_at_least(&mut document, 1, 4);
    save_bytes(&mut document)
}

pub fn normalize_ink_strokes(raw_paths: &[Vec<[f32; 2]>], pad_aspect: f32) -> NormalizedInk {
    let pad_aspect = if pad_aspect.is_finite() {
        pad_aspect.clamp(0.1, 10.0)
    } else {
        1.0
    };
    let mut physical: Vec<Vec<[f32; 2]>> = Vec::new();
    let mut min_x = f32::INFINITY;
    let mut max_x = f32::NEG_INFINITY;
    let mut min_y = f32::INFINITY;
    let mut max_y = f32::NEG_INFINITY;
    for path in raw_paths {
        let mut cleaned = Vec::new();
        for point in path {
            if !point[0].is_finite() || !point[1].is_finite() {
                continue;
            }
            let x = point[0].clamp(0.0, 1.0) * pad_aspect;
            let y = point[1].clamp(0.0, 1.0);
            min_x = min_x.min(x);
            max_x = max_x.max(x);
            min_y = min_y.min(y);
            max_y = max_y.max(y);
            cleaned.push([x, y]);
        }
        if !cleaned.is_empty() {
            physical.push(cleaned);
        }
    }
    if physical.is_empty() {
        return NormalizedInk {
            paths: Vec::new(),
            aspect: 1.5,
        };
    }
    let span = (max_x - min_x).max(max_y - min_y).max(0.18);
    let pad = span * 0.09;
    let x0 = min_x - pad;
    let x1 = max_x + pad;
    let y0 = min_y - pad;
    let y1 = max_y + pad;
    let width = (x1 - x0).max(0.02);
    let height = (y1 - y0).max(0.02);
    let mut paths = Vec::with_capacity(physical.len());
    for path in physical {
        let mut normalized = Vec::with_capacity(path.len());
        for point in path {
            let nx = (point[0] - x0) / width;
            let ny = 1.0 - (point[1] - y0) / height;
            if normalized.last().is_none_or(|last: &[f32; 2]| {
                (last[0] - nx).abs() > 0.0005 || (last[1] - ny).abs() > 0.0005
            }) {
                normalized.push([nx, ny]);
            }
        }
        if !normalized.is_empty() {
            paths.push(normalized);
        }
    }
    NormalizedInk {
        paths,
        aspect: width / height,
    }
}

fn ink_form_stream(ink: &NormalizedInk, color: [f32; 3]) -> Stream {
    let mut content = String::new();
    content.push_str("q\n1 J 1 j\n");
    content.push_str(&format!(
        "{} {} {} RG\n{} w\n",
        format_number(color[0]),
        format_number(color[1]),
        format_number(color[2]),
        format_number(INK_STROKE_WIDTH)
    ));
    for path in &ink.paths {
        for (index, point) in path.iter().enumerate() {
            let operator = if index == 0 { "m" } else { "l" };
            content.push_str(&format!(
                "{} {} {}\n",
                format_number(point[0]),
                format_number(point[1]),
                operator
            ));
        }
        content.push_str("S\n");
    }
    content.push_str("Q\n");
    let dict = dictionary! {
        "Type" => "XObject",
        "Subtype" => "Form",
        "BBox" => Object::Array(vec![0.into(), 0.into(), 1.into(), 1.into()]),
        "Resources" => Object::Dictionary(Dictionary::new()),
    };
    Stream::new(dict, content.into_bytes()).with_compression(true)
}

fn stamp_xobject_on_pages(
    input: &Path,
    pages: &[u32],
    xobject_id: Option<ObjectId>,
    build: impl FnOnce(&mut Document) -> ToolResult<ObjectId>,
    placement: SignaturePlacement,
    aspect: f32,
    preferred_resource: &str,
    cancel: &Cancellation,
) -> ToolResult<Vec<u8>> {
    cancel.check()?;
    let mut document = load_for_edit(input)?;
    let ids: Vec<ObjectId> = document.get_pages().into_values().collect();
    let total = ids.len() as u32;
    if total == 0 {
        return Err(PdfToolError::NoPages);
    }
    let pages = validate_pages(pages, total)?;
    let xobject_id = match xobject_id {
        Some(id) => id,
        None => build(&mut document)?,
    };
    for page in pages {
        cancel.check()?;
        let page_id = ids[page as usize];
        let frame = PageFrame::for_page(&document, page_id);
        let info = page_info_for_frame(&frame);
        let rect = info.stamp_rect(placement.anchor, placement.width_fraction, aspect);
        let matrix = stamp_matrix(&frame, rect);
        let name = insert_page_resource(
            &mut document,
            page_id,
            "XObject",
            preferred_resource,
            xobject_id,
        )?;
        let name = String::from_utf8_lossy(&name).into_owned();
        let content = format!("\nq\n{} cm\n/{} Do\nQ\n", format_matrix(matrix), name);
        append_page_content(&mut document, page_id, content.into_bytes())?;
    }
    ensure_version_at_least(&mut document, 1, 5);
    save_bytes(&mut document)
}

pub fn stamp_signature_image(
    input: &Path,
    pages: &[u32],
    image_bytes: &[u8],
    remove_white_background: bool,
    placement: SignaturePlacement,
    cancel: &Cancellation,
) -> ToolResult<Vec<u8>> {
    cancel.check()?;
    let decoded = decode_stamp_image(image_bytes, remove_white_background)?;
    if decoded.width == 0 || decoded.height == 0 {
        return Err(PdfToolError::InvalidSignature(
            "The signature image has no pixels".to_owned(),
        ));
    }
    if decoded.rgba.chunks_exact(4).all(|pixel| pixel[3] == 0) {
        return Err(PdfToolError::InvalidSignature(
            "The signature image is blank after removing the white background".to_owned(),
        ));
    }
    let aspect = decoded.width as f32 / decoded.height.max(1) as f32;
    stamp_xobject_on_pages(
        input,
        pages,
        None,
        |document| {
            Ok(embed_rgba_xobject(
                document,
                &decoded.rgba,
                decoded.width,
                decoded.height,
            ))
        },
        placement,
        aspect,
        "SigImg",
        cancel,
    )
}

pub fn stamp_signature_ink(
    input: &Path,
    pages: &[u32],
    ink: &NormalizedInk,
    color: [f32; 3],
    placement: SignaturePlacement,
    cancel: &Cancellation,
) -> ToolResult<Vec<u8>> {
    cancel.check()?;
    if ink.paths.is_empty() {
        return Err(PdfToolError::InvalidSignature(
            "Draw a signature before placing it on the PDF".to_owned(),
        ));
    }
    if !ink.aspect.is_finite() || ink.aspect <= 0.01 {
        return Err(PdfToolError::InvalidSignature(
            "The drawn signature has no usable size".to_owned(),
        ));
    }
    if color
        .iter()
        .any(|value| !value.is_finite() || !(0.0..=1.0).contains(value))
    {
        return Err(PdfToolError::InvalidSignature(
            "Ink color components must be between 0 and 1".to_owned(),
        ));
    }
    let stream = ink_form_stream(ink, color);
    stamp_xobject_on_pages(
        input,
        pages,
        None,
        |document| Ok(document.add_object(Object::Stream(stream))),
        placement,
        ink.aspect,
        "SigInk",
        cancel,
    )
}
