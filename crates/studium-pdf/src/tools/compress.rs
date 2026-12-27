//! PDF compression: structural optimisation plus optional image downsampling.

use super::{
    Cancellation, Dictionary, Document, Object, ObjectId, PdfToolError, ToolResult,
    ensure_version_at_least, load_for_edit,
};
use flate2::Compression;
use flate2::write::ZlibEncoder;
use image::{DynamicImage, GrayImage, ImageFormat, RgbImage, imageops::FilterType};
use lopdf::{SaveOptions, Stream};
use std::collections::HashSet;
use std::io::Write;
use std::path::Path;

const MAX_DECODED_IMAGE_BYTES: usize = 80_000_000;
const MAX_DECODED_STREAM_BYTES: usize = 128 * 1024 * 1024;

#[derive(Debug, Clone, PartialEq)]
pub struct CompressOptions {
    pub reduce_images: bool,
    pub max_image_edge: u32,
    pub jpeg_quality: u8,
}

impl Default for CompressOptions {
    fn default() -> Self {
        Self {
            reduce_images: false,
            max_image_edge: 1600,
            jpeg_quality: 82,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CompressionOutput {
    pub bytes: Vec<u8>,
    pub original_bytes: usize,
    pub smaller: bool,
    pub recompressed_images: u32,
}

fn zlib(data: &[u8]) -> Vec<u8> {
    let mut encoder = ZlibEncoder::new(Vec::new(), Compression::best());
    if encoder.write_all(data).is_err() {
        return Vec::new();
    }
    encoder.finish().unwrap_or_default()
}

fn name_is(dict: &Dictionary, key: &[u8], expected: &[u8]) -> bool {
    dict.get(key)
        .ok()
        .and_then(|value| value.as_name().ok())
        .is_some_and(|name| name == expected)
}

enum Pixels {
    Rgb(RgbImage),
    Gray(GrayImage),
}

impl Pixels {
    fn resize(&self, width: u32, height: u32) -> Pixels {
        match self {
            Pixels::Rgb(image) => Pixels::Rgb(image::imageops::resize(
                image,
                width,
                height,
                FilterType::CatmullRom,
            )),
            Pixels::Gray(image) => Pixels::Gray(image::imageops::resize(
                image,
                width,
                height,
                FilterType::CatmullRom,
            )),
        }
    }

    fn encode_jpeg(&self, quality: u8) -> Option<Vec<u8>> {
        let mut output = Vec::new();
        let mut encoder = image::codecs::jpeg::JpegEncoder::new_with_quality(&mut output, quality);
        let encoded = match self {
            Pixels::Rgb(image) => encoder.encode_image(image),
            Pixels::Gray(image) => encoder.encode_image(image),
        };
        encoded.ok().map(|_| output)
    }
}

fn decode_image_stream(stream: &Stream, width: u32, height: u32, gray: bool) -> Option<Pixels> {
    let expected_len = width as usize * height as usize * if gray { 1 } else { 3 };
    if expected_len > MAX_DECODED_IMAGE_BYTES {
        return None;
    }
    let dict = &stream.dict;
    if dict.has(b"DecodeParms") || dict.has(b"Decode") || dict.has(b"Mask") {
        return None;
    }
    let filter = dict
        .get(b"Filter")
        .ok()
        .and_then(|value| value.as_name().ok());
    let pixels = match filter {
        Some(name) if name == b"DCTDecode" => {
            let image =
                image::load_from_memory_with_format(&stream.content, ImageFormat::Jpeg).ok()?;
            if image.width() != width || image.height() != height {
                return None;
            }
            match (gray, image.color()) {
                (true, image::ColorType::L8) => Pixels::Gray(image.into_luma8()),
                (false, image::ColorType::Rgb8) => Pixels::Rgb(image.into_rgb8()),
                _ => return None,
            }
        }
        Some(name) if name == b"FlateDecode" => {
            let data = stream
                .decompressed_content_with_limit(expected_len + 1)
                .ok()?;
            if data.len() != expected_len {
                return None;
            }
            if gray {
                Pixels::Gray(GrayImage::from_raw(width, height, data)?)
            } else {
                Pixels::Rgb(RgbImage::from_raw(width, height, data)?)
            }
        }
        None => {
            if stream.content.len() != expected_len {
                return None;
            }
            if gray {
                Pixels::Gray(GrayImage::from_raw(width, height, stream.content.clone())?)
            } else {
                Pixels::Rgb(RgbImage::from_raw(width, height, stream.content.clone())?)
            }
        }
        _ => return None,
    };
    Some(pixels)
}

fn decode_gray_mask(stream: &Stream, width: u32, height: u32) -> Option<GrayImage> {
    let expected_len = width as usize * height as usize;
    if expected_len > MAX_DECODED_IMAGE_BYTES {
        return None;
    }
    let dict = &stream.dict;
    if !name_is(dict, b"ColorSpace", b"DeviceGray")
        || !dict.has(b"BitsPerComponent")
        || dict
            .get(b"BitsPerComponent")
            .ok()
            .and_then(|value| value.as_i64().ok())
            != Some(8)
        || dict.has(b"Mask")
        || dict.has(b"DecodeParms")
    {
        return None;
    }
    let filter = dict
        .get(b"Filter")
        .ok()
        .and_then(|value| value.as_name().ok());
    let data = match filter {
        Some(name) if name == b"FlateDecode" => stream
            .decompressed_content_with_limit(expected_len + 1)
            .ok()?,
        None => stream.content.clone(),
        _ => return None,
    };
    if data.len() != expected_len {
        return None;
    }
    GrayImage::from_raw(width, height, data)
}

struct ImageReplacement {
    image_id: ObjectId,
    image_dict: Dictionary,
    image_content: Vec<u8>,
    mask: Option<(ObjectId, Dictionary, Vec<u8>)>,
}

fn downscale_images(
    document: &mut Document,
    options: &CompressOptions,
    cancel: &Cancellation,
) -> ToolResult<u32> {
    let ids: Vec<ObjectId> = document.objects.keys().copied().collect();
    let mut replacements = Vec::new();
    let mut claimed_masks = HashSet::new();
    for id in ids {
        cancel.check()?;
        let Ok(stream) = document.get_object(id).and_then(Object::as_stream) else {
            continue;
        };
        let dict = &stream.dict;
        if !name_is(dict, b"Subtype", b"Image") || dict.has(b"Mask") || dict.has(b"Decode") {
            continue;
        }
        if dict
            .get(b"ImageMask")
            .ok()
            .and_then(|value| value.as_bool().ok())
            == Some(true)
        {
            continue;
        }
        let width = dict
            .get(b"Width")
            .ok()
            .and_then(|value| value.as_i64().ok());
        let height = dict
            .get(b"Height")
            .ok()
            .and_then(|value| value.as_i64().ok());
        let (Some(width), Some(height)) = (width, height) else {
            continue;
        };
        if width <= 0 || height <= 0 {
            continue;
        }
        let (width, height) = (width as u32, height as u32);
        if width.max(height) <= options.max_image_edge {
            continue;
        }
        if width as usize * height as usize > MAX_DECODED_IMAGE_BYTES / 3 {
            continue;
        }
        if dict
            .get(b"BitsPerComponent")
            .ok()
            .and_then(|value| value.as_i64().ok())
            != Some(8)
        {
            continue;
        }
        let gray = if name_is(dict, b"ColorSpace", b"DeviceGray") {
            true
        } else if name_is(dict, b"ColorSpace", b"DeviceRGB") {
            false
        } else {
            continue;
        };
        let Some(pixels) = decode_image_stream(stream, width, height, gray) else {
            continue;
        };
        let mask_info = match dict.get(b"SMask") {
            Ok(Object::Reference(mask_id)) => {
                if claimed_masks.contains(mask_id) {
                    continue;
                }
                let Ok(mask_stream) = document.get_object(*mask_id).and_then(Object::as_stream)
                else {
                    continue;
                };
                let Some(mask) = decode_gray_mask(mask_stream, width, height) else {
                    continue;
                };
                Some((
                    *mask_id,
                    mask_stream.dict.clone(),
                    mask_stream.content.len(),
                    mask,
                ))
            }
            Ok(_) => continue,
            Err(_) => None,
        };
        let scale = options.max_image_edge as f32 / width.max(height) as f32;
        let new_width = ((width as f32 * scale).round() as u32).clamp(1, width);
        let new_height = ((height as f32 * scale).round() as u32).clamp(1, height);
        if new_width == width && new_height == height {
            continue;
        }
        let resized = pixels.resize(new_width, new_height);
        let Some(jpeg) = resized.encode_jpeg(options.jpeg_quality) else {
            continue;
        };
        let new_mask = mask_info.as_ref().map(|(_, _, _, mask)| {
            let resized_mask =
                image::imageops::resize(mask, new_width, new_height, FilterType::CatmullRom);
            let raw = resized_mask.into_raw();
            (zlib(&raw), raw.len())
        });
        let old_size =
            stream.content.len() + mask_info.as_ref().map(|(_, _, len, _)| *len).unwrap_or(0);
        let new_size = jpeg.len()
            + new_mask
                .as_ref()
                .map(|(compressed, _)| compressed.len())
                .unwrap_or(0);
        if new_size >= old_size {
            continue;
        }
        let mut new_dict = dict.clone();
        new_dict.set("Width", Object::Integer(new_width as i64));
        new_dict.set("Height", Object::Integer(new_height as i64));
        new_dict.set("BitsPerComponent", Object::Integer(8));
        new_dict.set("Filter", "DCTDecode");
        new_dict.remove(b"DecodeParms");
        let mask = mask_info.map(|(mask_id, mut mask_dict, _, _)| {
            claimed_masks.insert(mask_id);
            mask_dict.set("Width", Object::Integer(new_width as i64));
            mask_dict.set("Height", Object::Integer(new_height as i64));
            mask_dict.set("ColorSpace", "DeviceGray");
            mask_dict.set("BitsPerComponent", Object::Integer(8));
            mask_dict.set("Filter", "FlateDecode");
            mask_dict.remove(b"DecodeParms");
            let compressed = new_mask
                .map(|(compressed, _)| compressed)
                .unwrap_or_default();
            (mask_id, mask_dict, compressed)
        });
        replacements.push(ImageReplacement {
            image_id: id,
            image_dict: new_dict,
            image_content: jpeg,
            mask,
        });
    }
    let count = replacements.len() as u32;
    for replacement in replacements {
        if let Ok(Object::Stream(stream)) = document.get_object_mut(replacement.image_id) {
            stream.dict = replacement.image_dict;
            stream.content = replacement.image_content;
        }
        if let Some((mask_id, mask_dict, mask_content)) = replacement.mask {
            if let Ok(Object::Stream(stream)) = document.get_object_mut(mask_id) {
                stream.dict = mask_dict;
                stream.content = mask_content;
            }
        }
    }
    Ok(count)
}

fn recompress_flate_streams(document: &mut Document, cancel: &Cancellation) -> ToolResult<()> {
    let ids: Vec<ObjectId> = document.objects.keys().copied().collect();
    for id in ids {
        cancel.check()?;
        let Ok(stream) = document.get_object(id).and_then(Object::as_stream) else {
            continue;
        };
        let dict = &stream.dict;
        if name_is(dict, b"Subtype", b"Image")
            || name_is(dict, b"Type", b"XRef")
            || name_is(dict, b"Type", b"ObjStm")
            || dict.has(b"DecodeParms")
        {
            continue;
        }
        let filter = dict
            .get(b"Filter")
            .ok()
            .and_then(|value| value.as_name().ok());
        if filter != Some(b"FlateDecode".as_slice()) {
            continue;
        }
        let old_len = stream.content.len();
        let Ok(decoded) = stream.decompressed_content_with_limit(MAX_DECODED_STREAM_BYTES) else {
            continue;
        };
        let compressed = zlib(&decoded);
        if compressed.is_empty() || compressed.len() + 8 >= old_len {
            continue;
        }
        if let Ok(Object::Stream(stream)) = document.get_object_mut(id) {
            stream.content = compressed;
        }
    }
    Ok(())
}

fn save_modern(document: &mut Document) -> ToolResult<Vec<u8>> {
    let options = SaveOptions::builder()
        .use_object_streams(true)
        .use_xref_streams(true)
        .max_objects_per_stream(200)
        .compression_level(9)
        .build();
    let mut bytes = Vec::new();
    document
        .save_with_options(&mut bytes, options)
        .map_err(|error| {
            PdfToolError::Parse(format!("failed to write the compressed PDF ({error})"))
        })?;
    Ok(bytes)
}

/// Rebuild a PDF with pruned objects, maximally compressed streams and object
/// streams, optionally downsampling large images. The caller decides whether
/// to keep the result based on `smaller`.
pub fn compress_pdf(
    input: &Path,
    options: &CompressOptions,
    cancel: &Cancellation,
) -> ToolResult<CompressionOutput> {
    cancel.check()?;
    if options.reduce_images
        && (!(400..=6000).contains(&options.max_image_edge)
            || !(30..=95).contains(&options.jpeg_quality))
    {
        return Err(PdfToolError::InvalidOption(
            "Image reduction needs a maximum edge between 400 and 6000 pixels and JPEG quality between 30 and 95".to_owned(),
        ));
    }
    let original_bytes = std::fs::metadata(input)
        .map_err(|error| PdfToolError::Io(error.to_string()))?
        .len() as usize;
    let mut document = load_for_edit(input)?;
    let recompressed_images = if options.reduce_images {
        downscale_images(&mut document, options, cancel)?
    } else {
        0
    };
    cancel.check()?;
    document.prune_objects();
    document.compress();
    recompress_flate_streams(&mut document, cancel)?;
    ensure_version_at_least(&mut document, 1, 5);
    cancel.check()?;
    let mut bytes = save_modern(&mut document)?;
    if bytes.len() >= original_bytes {
        let mut traditional = Vec::new();
        if document.save_to(&mut traditional).is_ok() && traditional.len() < bytes.len() {
            bytes = traditional;
        }
    }
    let smaller = bytes.len() < original_bytes;
    Ok(CompressionOutput {
        bytes,
        original_bytes,
        smaller,
        recompressed_images,
    })
}

#[allow(dead_code)]
fn _keep_dynamic_image_import(_: DynamicImage) {}
