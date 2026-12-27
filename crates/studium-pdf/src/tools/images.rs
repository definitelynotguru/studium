//! Image decoding, XObject embedding, image-to-PDF conversion and signature
//! image preparation built on the `image` crate.

use super::content_stream;
use super::{Cancellation, Document, Object, ObjectId, PdfToolError, ToolResult, save_bytes};
use flate2::Compression;
use flate2::write::ZlibEncoder;
use image::metadata::Orientation;
use image::{DynamicImage, ImageDecoder, ImageFormat, ImageReader};
use lopdf::dictionary;
use std::io::{Cursor, Write};

const MAX_SIGNATURE_EDGE: u32 = 2000;
const MAX_CONVERT_EDGE: u32 = 6000;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DecodedImage {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ImagePageFit {
    ImageSize,
    A4,
    Letter,
}

impl ImagePageFit {
    pub fn paper_size(self) -> Option<(f32, f32)> {
        match self {
            Self::ImageSize => None,
            Self::A4 => Some((595.28, 841.89)),
            Self::Letter => Some((612.0, 792.0)),
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct ImageToPdfOptions {
    pub fit: ImagePageFit,
    pub dpi: f32,
    pub margin_pt: f32,
}

impl Default for ImageToPdfOptions {
    fn default() -> Self {
        Self {
            fit: ImagePageFit::ImageSize,
            dpi: 150.0,
            margin_pt: 24.0,
        }
    }
}

fn zlib(data: &[u8]) -> Vec<u8> {
    let mut encoder = ZlibEncoder::new(Vec::new(), Compression::best());
    if encoder.write_all(data).is_err() {
        return Vec::new();
    }
    encoder.finish().unwrap_or_default()
}

/// Display dimensions of an image after EXIF orientation and the same
/// 6000-pixel longest-edge cap used when converting images to PDF.
pub fn image_dimensions(bytes: &[u8]) -> ToolResult<(u32, u32)> {
    let reader = ImageReader::new(Cursor::new(bytes))
        .with_guessed_format()
        .map_err(|error| PdfToolError::InvalidImage(error.to_string()))?;
    let mut decoder = reader
        .into_decoder()
        .map_err(|error| PdfToolError::InvalidImage(error.to_string()))?;
    let orientation = decoder.orientation().unwrap_or(Orientation::NoTransforms);
    let (width, height) = decoder.dimensions();
    let (width, height) = match orientation {
        Orientation::Rotate90
        | Orientation::Rotate270
        | Orientation::Rotate90FlipH
        | Orientation::Rotate270FlipH => (height, width),
        _ => (width, height),
    };
    if width == 0 || height == 0 {
        return Err(PdfToolError::InvalidImage(
            "The image has no pixels".to_owned(),
        ));
    }
    let max_edge = width.max(height);
    if max_edge > MAX_CONVERT_EDGE {
        let scale = MAX_CONVERT_EDGE as f32 / max_edge as f32;
        Ok((
            ((width as f32 * scale).round() as u32).max(1),
            ((height as f32 * scale).round() as u32).max(1),
        ))
    } else {
        Ok((width, height))
    }
}

fn decode_oriented(bytes: &[u8]) -> ToolResult<(DynamicImage, Orientation)> {
    let reader = ImageReader::new(Cursor::new(bytes))
        .with_guessed_format()
        .map_err(|error| PdfToolError::InvalidImage(error.to_string()))?;
    let mut decoder = reader
        .into_decoder()
        .map_err(|error| PdfToolError::InvalidImage(error.to_string()))?;
    let orientation = decoder.orientation().unwrap_or(Orientation::NoTransforms);
    let mut image = DynamicImage::from_decoder(decoder)
        .map_err(|error| PdfToolError::InvalidImage(error.to_string()))?;
    image.apply_orientation(orientation);
    Ok((image, orientation))
}

/// Decode a signature image, apply EXIF orientation, cap its size and
/// optionally make near-white pixels transparent.
pub fn decode_signature_image(
    bytes: &[u8],
    remove_white_background: bool,
    max_edge: u32,
) -> ToolResult<DecodedImage> {
    let (image, _) = decode_oriented(bytes)?;
    let max_edge = max_edge.max(32);
    let image = if image.width().max(image.height()) > max_edge {
        image.resize(max_edge, max_edge, image::imageops::FilterType::CatmullRom)
    } else {
        image
    };
    let rgba_image = image.to_rgba8();
    let (width, height) = rgba_image.dimensions();
    let mut rgba = rgba_image.into_raw();
    if remove_white_background {
        for pixel in rgba.chunks_exact_mut(4) {
            if pixel[0] >= 242 && pixel[1] >= 242 && pixel[2] >= 242 {
                pixel[3] = 0;
            }
        }
    }
    Ok(DecodedImage {
        width,
        height,
        rgba,
    })
}

pub(crate) fn decode_stamp_image(
    bytes: &[u8],
    remove_white_background: bool,
) -> ToolResult<DecodedImage> {
    decode_signature_image(bytes, remove_white_background, MAX_SIGNATURE_EDGE)
}

/// Embed RGBA pixels as an RGB image XObject with an optional soft mask.
pub(crate) fn embed_rgba_xobject(
    document: &mut Document,
    rgba: &[u8],
    width: u32,
    height: u32,
) -> ObjectId {
    let pixel_count = width as usize * height as usize;
    let has_alpha = rgba
        .chunks_exact(4)
        .take(pixel_count)
        .any(|pixel| pixel[3] != 255);
    let mut rgb = Vec::with_capacity(pixel_count * 3);
    for pixel in rgba.chunks_exact(4).take(pixel_count) {
        rgb.extend_from_slice(&pixel[..3]);
    }
    let rgb_compressed = zlib(&rgb);
    let mut dict = dictionary! {
        "Type" => "XObject",
        "Subtype" => "Image",
        "Width" => Object::Integer(width as i64),
        "Height" => Object::Integer(height as i64),
        "ColorSpace" => "DeviceRGB",
        "BitsPerComponent" => Object::Integer(8),
        "Filter" => "FlateDecode",
    };
    if has_alpha {
        let mut alpha = Vec::with_capacity(pixel_count);
        for pixel in rgba.chunks_exact(4).take(pixel_count) {
            alpha.push(pixel[3]);
        }
        let alpha_compressed = zlib(&alpha);
        let mask_dict = dictionary! {
            "Type" => "XObject",
            "Subtype" => "Image",
            "Width" => Object::Integer(width as i64),
            "Height" => Object::Integer(height as i64),
            "ColorSpace" => "DeviceGray",
            "BitsPerComponent" => Object::Integer(8),
            "Filter" => "FlateDecode",
        };
        let mask_id = document.add_object(Object::Stream(lopdf::Stream::new(
            mask_dict,
            alpha_compressed,
        )));
        dict.set("SMask", Object::Reference(mask_id));
    }
    document.add_object(Object::Stream(lopdf::Stream::new(dict, rgb_compressed)))
}

enum PreparedImage {
    JpegPassthrough {
        bytes: Vec<u8>,
        width: u32,
        height: u32,
        gray: bool,
    },
    Rgba {
        rgba: Vec<u8>,
        width: u32,
        height: u32,
    },
}

fn prepare_image(bytes: &[u8]) -> ToolResult<PreparedImage> {
    let format = image::guess_format(bytes)
        .map_err(|_| PdfToolError::InvalidImage("This file is not a supported image".to_owned()))?;
    let reader = ImageReader::new(Cursor::new(bytes))
        .with_guessed_format()
        .map_err(|error| PdfToolError::InvalidImage(error.to_string()))?;
    let mut decoder = reader
        .into_decoder()
        .map_err(|error| PdfToolError::InvalidImage(error.to_string()))?;
    let orientation = decoder.orientation().unwrap_or(Orientation::NoTransforms);
    let mut image = DynamicImage::from_decoder(decoder)
        .map_err(|error| PdfToolError::InvalidImage(error.to_string()))?;
    let original_width = image.width();
    let original_height = image.height();
    let color = image.color();
    if format == ImageFormat::Jpeg
        && orientation == Orientation::NoTransforms
        && original_width.max(original_height) <= MAX_CONVERT_EDGE
        && matches!(color, image::ColorType::L8 | image::ColorType::Rgb8)
    {
        return Ok(PreparedImage::JpegPassthrough {
            bytes: bytes.to_vec(),
            width: original_width,
            height: original_height,
            gray: color == image::ColorType::L8,
        });
    }
    image.apply_orientation(orientation);
    let image = if image.width().max(image.height()) > MAX_CONVERT_EDGE {
        image.resize(
            MAX_CONVERT_EDGE,
            MAX_CONVERT_EDGE,
            image::imageops::FilterType::CatmullRom,
        )
    } else {
        image
    };
    let rgba_image = image.to_rgba8();
    let (width, height) = rgba_image.dimensions();
    Ok(PreparedImage::Rgba {
        rgba: rgba_image.into_raw(),
        width,
        height,
    })
}

fn jpeg_xobject(
    document: &mut Document,
    bytes: Vec<u8>,
    width: u32,
    height: u32,
    gray: bool,
) -> ObjectId {
    let dict = dictionary! {
        "Type" => "XObject",
        "Subtype" => "Image",
        "Width" => Object::Integer(width as i64),
        "Height" => Object::Integer(height as i64),
        "ColorSpace" => if gray { "DeviceGray" } else { "DeviceRGB" },
        "BitsPerComponent" => Object::Integer(8),
        "Filter" => "DCTDecode",
    };
    document.add_object(Object::Stream(lopdf::Stream::new(dict, bytes)))
}

pub fn image_page_layout(
    pixel_width: u32,
    pixel_height: u32,
    options: &ImageToPdfOptions,
) -> (f32, f32, f32, f32, f32, f32) {
    let image_w = pixel_width.max(1) as f32;
    let image_h = pixel_height.max(1) as f32;
    match options.fit.paper_size() {
        None => {
            let scale = 72.0 / options.dpi.max(1.0);
            let page_w = (image_w * scale).max(1.0);
            let page_h = (image_h * scale).max(1.0);
            (page_w, page_h, 0.0, 0.0, page_w, page_h)
        }
        Some((paper_w, paper_h)) => {
            let (page_w, page_h) = if image_w > image_h {
                (paper_h, paper_w)
            } else {
                (paper_w, paper_h)
            };
            let margin = options.margin_pt.clamp(0.0, page_w.min(page_h) / 4.0);
            let available_w = (page_w - 2.0 * margin).max(1.0);
            let available_h = (page_h - 2.0 * margin).max(1.0);
            let scale = (available_w / image_w).min(available_h / image_h);
            let draw_w = image_w * scale;
            let draw_h = image_h * scale;
            let draw_x = (page_w - draw_w) / 2.0;
            let draw_y = (page_h - draw_h) / 2.0;
            (page_w, page_h, draw_x, draw_y, draw_w, draw_h)
        }
    }
}

/// Convert images to a new PDF with one image per page. JPEG images without
/// rotation metadata keep their original DCT data; other formats embed
/// lossless pixels with a soft mask when they carry transparency.
pub fn images_to_pdf(
    images: &[Vec<u8>],
    options: &ImageToPdfOptions,
    cancel: &Cancellation,
) -> ToolResult<Vec<u8>> {
    cancel.check()?;
    if images.is_empty() {
        return Err(PdfToolError::EmptyInput);
    }
    if !options.dpi.is_finite() || !(36.0..=1200.0).contains(&options.dpi) {
        return Err(PdfToolError::InvalidOption(
            "Resolution must be between 36 and 1200 DPI".to_owned(),
        ));
    }
    if !options.margin_pt.is_finite() || !(0.0..=144.0).contains(&options.margin_pt) {
        return Err(PdfToolError::InvalidOption(
            "Margin must be between 0 and 144 points".to_owned(),
        ));
    }
    let mut document = Document::with_version("1.5");
    let pages_id = document.new_object_id();
    let mut kids = Vec::with_capacity(images.len());
    for bytes in images {
        cancel.check()?;
        let (xobject_id, pixel_width, pixel_height) = match prepare_image(bytes)? {
            PreparedImage::JpegPassthrough {
                bytes,
                width,
                height,
                gray,
            } => (
                jpeg_xobject(&mut document, bytes, width, height, gray),
                width,
                height,
            ),
            PreparedImage::Rgba {
                rgba,
                width,
                height,
            } => (
                embed_rgba_xobject(&mut document, &rgba, width, height),
                width,
                height,
            ),
        };
        let (page_w, page_h, draw_x, draw_y, draw_w, draw_h) =
            image_page_layout(pixel_width, pixel_height, options);
        let content = format!(
            "q\n{} 0 0 {} {} {} cm\n/Im0 Do\nQ\n",
            draw_w, draw_h, draw_x, draw_y
        );
        let content_id = document.add_object(Object::Stream(content_stream(content.into_bytes())));
        let resources = dictionary! {
            "XObject" => Object::Dictionary(dictionary! {
                "Im0" => Object::Reference(xobject_id),
            }),
        };
        let page_id = document.add_object(Object::Dictionary(dictionary! {
            "Type" => "Page",
            "Parent" => Object::Reference(pages_id),
            "MediaBox" => Object::Array(vec![
                0.into(),
                0.into(),
                Object::from(page_w),
                Object::from(page_h),
            ]),
            "Resources" => Object::Dictionary(resources),
            "Contents" => Object::Reference(content_id),
        }));
        kids.push(Object::Reference(page_id));
    }
    let count = kids.len() as i64;
    document.objects.insert(
        pages_id,
        Object::Dictionary(dictionary! {
            "Type" => "Pages",
            "Kids" => Object::Array(kids),
            "Count" => Object::Integer(count),
        }),
    );
    let catalog_id = document.add_object(Object::Dictionary(dictionary! {
        "Type" => "Catalog",
        "Pages" => Object::Reference(pages_id),
    }));
    let info_id = document.add_object(Object::Dictionary(dictionary! {
        "Producer" => Object::string_literal("Studium PDF Tools"),
    }));
    document.trailer.set("Root", Object::Reference(catalog_id));
    document.trailer.set("Info", Object::Reference(info_id));
    document.compress();
    save_bytes(&mut document)
}
