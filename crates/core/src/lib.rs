//! Extract per-page text and native embedded images from PDF bytes.
//!
//! The core takes the whole PDF as `&[u8]` and never touches the filesystem, threads or native
//! libraries, so the same code runs in the CLI and in a `wasm32-unknown-unknown` build.

use std::collections::{HashMap, HashSet};
use std::fmt;
use std::io;

use lopdf::{DEFAULT_MAX_DECOMPRESSED_SIZE, Dictionary, Document, Object, ObjectId};
use serde::Serialize;

/// Everything extracted from one PDF, serialised as `manifest.json` by the CLI.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Manifest {
    pub page_count: u32,
    pub pages: Vec<Page>,
    pub images: Vec<Image>,
    pub warnings: Vec<Warning>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Page {
    /// 1-based page number.
    pub page: u32,
    pub text: String,
    /// File names (see [`Image::file_name`]) of the images this page uses.
    pub images: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Image {
    pub file_name: String,
    pub format: ImageFormat,
    pub width: u32,
    pub height: u32,
    /// Size in bytes of the written file.
    pub byte_size: u64,
    /// First page that uses the image.
    pub page: u32,
    /// Every page that uses the image; the file is written once.
    pub pages: Vec<u32>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum ImageFormat {
    /// DCTDecode stream, copied verbatim.
    Jpg,
    /// JPXDecode stream, copied verbatim.
    Jp2,
    /// Raw or Flate (or other lossless filter) pixel data, encoded as PNG.
    Png,
}

impl ImageFormat {
    pub fn extension(self) -> &'static str {
        match self {
            ImageFormat::Jpg => "jpg",
            ImageFormat::Jp2 => "jp2",
            ImageFormat::Png => "png",
        }
    }
}

/// A page, image or text problem that was skipped while extraction continued.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Warning {
    pub page: Option<u32>,
    /// PDF object reference such as `"12 0 R"`, when the problem is tied to one object.
    pub object: Option<String>,
    pub message: String,
}

#[derive(Debug)]
pub enum ExtractError {
    /// The input could not be parsed as a PDF.
    NotPdf(String),
    /// The image callback failed; extraction stops.
    Sink {
        file_name: String,
        source: io::Error,
    },
}

impl fmt::Display for ExtractError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ExtractError::NotPdf(reason) => write!(f, "not a readable PDF: {reason}"),
            ExtractError::Sink { file_name, source } => {
                write!(f, "cannot store image {file_name}: {source}")
            }
        }
    }
}

impl std::error::Error for ExtractError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            ExtractError::NotPdf(_) => None,
            ExtractError::Sink { source, .. } => Some(source),
        }
    }
}

/// Extract text and images page by page.
///
/// Each image is encoded and handed to `on_image(file_name, bytes)` as soon as it is found and
/// then dropped, so at most one decoded image is held in memory. An image used on several pages
/// is passed once. Problems with a page or image become [`Manifest::warnings`]; only an
/// unreadable PDF or a failing `on_image` returns an error.
pub fn extract<F>(pdf: &[u8], mut on_image: F) -> Result<Manifest, ExtractError>
where
    F: FnMut(&str, &[u8]) -> io::Result<()>,
{
    let doc = Document::load_mem(pdf).map_err(|e| ExtractError::NotPdf(e.to_string()))?;
    let page_ids = doc.get_pages();

    let mut manifest = Manifest {
        page_count: page_ids.len() as u32,
        pages: Vec::with_capacity(page_ids.len()),
        images: Vec::new(),
        warnings: Vec::new(),
    };
    // Image object -> index in `manifest.images`, or `None` when it was skipped with a warning.
    let mut seen: HashMap<ObjectId, Option<usize>> = HashMap::new();

    for (&number, &page_id) in &page_ids {
        let text = match doc.extract_text(&[number]) {
            Ok(text) => text,
            Err(e) => {
                manifest
                    .warnings
                    .push(warning(number, None, format!("text skipped: {e}")));
                String::new()
            }
        };

        let mut image_ids = Vec::new();
        match page_resources(&doc, page_id) {
            Ok(Some(resources)) => {
                collect_images(&doc, resources, &mut HashSet::new(), &mut image_ids)
            }
            Ok(None) => {}
            Err(e) => {
                manifest
                    .warnings
                    .push(warning(number, None, format!("resources skipped: {e}")))
            }
        }

        let mut page = Page {
            page: number,
            text,
            images: Vec::new(),
        };
        for id in image_ids {
            let index = match seen.get(&id) {
                Some(&index) => index,
                None => {
                    let index = match encode_image(&doc, id) {
                        Ok(encoded) => {
                            let file_name =
                                format!("img-{}-{}.{}", id.0, id.1, encoded.format.extension());
                            on_image(&file_name, &encoded.bytes).map_err(|source| {
                                ExtractError::Sink {
                                    file_name: file_name.clone(),
                                    source,
                                }
                            })?;
                            manifest.images.push(Image {
                                file_name,
                                format: encoded.format,
                                width: encoded.width,
                                height: encoded.height,
                                byte_size: encoded.bytes.len() as u64,
                                page: number,
                                pages: Vec::new(),
                            });
                            Some(manifest.images.len() - 1)
                        }
                        Err(reason) => {
                            manifest.warnings.push(warning(
                                number,
                                Some(id),
                                format!("image skipped: {reason}"),
                            ));
                            None
                        }
                    };
                    seen.insert(id, index);
                    index
                }
            };
            if let Some(index) = index {
                let image = &mut manifest.images[index];
                if image.pages.last() != Some(&number) {
                    image.pages.push(number);
                    page.images.push(image.file_name.clone());
                }
            }
        }
        manifest.pages.push(page);
    }
    Ok(manifest)
}

fn warning(page: u32, object: Option<ObjectId>, message: String) -> Warning {
    Warning {
        page: Some(page),
        object: object.map(|(num, generation)| format!("{num} {generation} R")),
        message,
    }
}

/// The `/Resources` that apply to a page: its own, or the nearest inherited one.
fn page_resources(doc: &Document, page_id: ObjectId) -> lopdf::Result<Option<&Dictionary>> {
    // `get_page_resources` returns the nearest direct dictionary only when nothing nearer was a
    // reference, so a direct dictionary always wins over the first referenced one.
    let (direct, referenced) = doc.get_page_resources(page_id)?;
    match (direct, referenced.first()) {
        (Some(dict), _) => Ok(Some(dict)),
        (None, Some(&id)) => doc.get_dictionary(id).map(Some),
        (None, None) => Ok(None),
    }
}

/// Appends the image XObjects reachable from `resources`, descending into Form XObjects.
/// Unresolvable entries are ignored here; a bad image stream is reported by `encode_image`.
fn collect_images(
    doc: &Document,
    resources: &Dictionary,
    forms: &mut HashSet<ObjectId>,
    out: &mut Vec<ObjectId>,
) {
    let Some(xobjects) = resources
        .get(b"XObject")
        .ok()
        .and_then(|o| doc.dereference(o).ok())
        .and_then(|(_, o)| o.as_dict().ok())
    else {
        return;
    };
    for (_, value) in xobjects.iter() {
        let Ok(id) = value.as_reference() else {
            continue;
        };
        let Ok(stream) = doc.get_object(id).and_then(Object::as_stream) else {
            continue;
        };
        match stream.dict.get(b"Subtype").and_then(Object::as_name) {
            Ok(b"Image") if !out.contains(&id) => out.push(id),
            Ok(b"Form") if forms.insert(id) => {
                let nested = stream
                    .dict
                    .get(b"Resources")
                    .ok()
                    .and_then(|o| doc.dereference(o).ok())
                    .and_then(|(_, o)| o.as_dict().ok());
                if let Some(nested) = nested {
                    collect_images(doc, nested, forms, out);
                }
            }
            _ => {}
        }
    }
}

struct Encoded {
    format: ImageFormat,
    width: u32,
    height: u32,
    bytes: Vec<u8>,
}

fn encode_image(doc: &Document, id: ObjectId) -> Result<Encoded, String> {
    let stream = doc
        .get_object(id)
        .and_then(Object::as_stream)
        .map_err(|e| e.to_string())?;
    let dict = &stream.dict;
    let width = dimension(dict, b"Width")?;
    let height = dimension(dict, b"Height")?;
    let filters = stream.filters().unwrap_or_default();

    let passthrough = match filters.last() {
        Some(&(b"DCTDecode" | b"DCT")) => Some(ImageFormat::Jpg),
        Some(&b"JPXDecode") => Some(ImageFormat::Jp2),
        _ => None,
    };
    if let Some(format) = passthrough {
        if filters.len() > 1 {
            return Err("filters chained before DCTDecode/JPXDecode are not supported".into());
        }
        return Ok(Encoded {
            format,
            width,
            height,
            bytes: stream.content.clone(),
        });
    }

    if let Some(filter) = filters
        .iter()
        .find(|f| matches!(**f, b"CCITTFaxDecode" | b"CCF" | b"JBIG2Decode"))
    {
        return Err(format!(
            "unsupported filter {}",
            String::from_utf8_lossy(filter)
        ));
    }
    if dict
        .get(b"ImageMask")
        .and_then(Object::as_bool)
        .unwrap_or(false)
    {
        return Err("image masks are not supported".into());
    }
    let bits = dict
        .get(b"BitsPerComponent")
        .and_then(Object::as_i64)
        .map_err(|_| "missing BitsPerComponent")?;
    if bits != 8 {
        return Err(format!("unsupported bit depth {bits}"));
    }
    let color = color_type(doc, dict)?;
    let channels = if color == png::ColorType::Rgb { 3 } else { 1 };
    let expected = (width as usize)
        .checked_mul(height as usize)
        .and_then(|n| n.checked_mul(channels))
        .ok_or("image dimensions overflow")?;

    let data = stream
        .decompressed_content_with_limit(DEFAULT_MAX_DECOMPRESSED_SIZE)
        .map_err(|e| e.to_string())?;
    if data.len() < expected {
        return Err(format!(
            "pixel data is {} bytes, expected {expected}",
            data.len()
        ));
    }

    let mut bytes = Vec::new();
    let mut encoder = png::Encoder::new(&mut bytes, width, height);
    encoder.set_color(color);
    encoder.set_depth(png::BitDepth::Eight);
    let mut writer = encoder.write_header().map_err(|e| e.to_string())?;
    writer
        .write_image_data(&data[..expected])
        .map_err(|e| e.to_string())?;
    writer.finish().map_err(|e| e.to_string())?;
    Ok(Encoded {
        format: ImageFormat::Png,
        width,
        height,
        bytes,
    })
}

fn dimension(dict: &Dictionary, key: &[u8]) -> Result<u32, String> {
    let name = String::from_utf8_lossy(key);
    let value = dict
        .get(key)
        .and_then(Object::as_i64)
        .map_err(|_| format!("missing {name}"))?;
    u32::try_from(value)
        .ok()
        .filter(|&v| v > 0)
        .ok_or_else(|| format!("invalid {name} {value}"))
}

/// RGB or gray, from DeviceRGB/DeviceGray or an ICCBased profile with 3 or 1 components.
fn color_type(doc: &Document, dict: &Dictionary) -> Result<png::ColorType, String> {
    let space = dict.get(b"ColorSpace").map_err(|_| "missing ColorSpace")?;
    let (_, space) = doc.dereference(space).map_err(|e| e.to_string())?;
    let name = match space {
        Object::Name(name) => name.as_slice(),
        Object::Array(items) => items.first().and_then(|o| o.as_name().ok()).unwrap_or(b"?"),
        _ => b"?",
    };
    match name {
        b"DeviceRGB" | b"RGB" => Ok(png::ColorType::Rgb),
        b"DeviceGray" | b"G" => Ok(png::ColorType::Grayscale),
        b"ICCBased" => {
            let components = space
                .as_array()
                .ok()
                .and_then(|items| items.get(1))
                .and_then(|o| doc.dereference(o).ok())
                .and_then(|(_, o)| o.as_stream().ok())
                .and_then(|s| s.dict.get(b"N").and_then(Object::as_i64).ok());
            match components {
                Some(3) => Ok(png::ColorType::Rgb),
                Some(1) => Ok(png::ColorType::Grayscale),
                other => Err(format!(
                    "unsupported color space ICCBased with {other:?} components"
                )),
            }
        }
        other => Err(format!(
            "unsupported color space {}",
            String::from_utf8_lossy(other)
        )),
    }
}
