//! Builds small fixture PDFs in memory for the core and CLI tests.
#![allow(dead_code)]

use lopdf::{Document, Object, ObjectId, Stream, dictionary};

/// Bytes shaped like a JPEG (SOI ... EOI). DCT streams are copied verbatim, never decoded,
/// so the payload only has to round-trip byte for byte.
pub const JPEG_BYTES: &[u8] = &[
    0xFF, 0xD8, 0xFF, 0xE0, 0x00, 0x10, b'J', b'F', b'I', b'F', 0x00, 0x01, 0x01, 0x00, 0x00, 0x01,
    0x00, 0x01, 0x00, 0x00, 0x01, 0x02, 0x03, 0x04, 0xFF, 0xD9,
];

pub struct Fixture {
    doc: Document,
    pages_id: ObjectId,
    font_id: ObjectId,
    kids: Vec<Object>,
}

impl Default for Fixture {
    fn default() -> Self {
        Self::new()
    }
}

impl Fixture {
    pub fn new() -> Self {
        let mut doc = Document::with_version("1.5");
        let pages_id = doc.new_object_id();
        let font_id = doc.add_object(dictionary! {
            "Type" => "Font",
            "Subtype" => "Type1",
            "BaseFont" => "Helvetica",
            "Encoding" => "WinAnsiEncoding",
        });
        Fixture {
            doc,
            pages_id,
            font_id,
            kids: Vec::new(),
        }
    }

    pub fn add_stream(&mut self, stream: Stream) -> ObjectId {
        self.doc.add_object(stream)
    }

    /// A Form XObject that draws the given XObjects (nested images).
    pub fn add_form(&mut self, xobjects: &[(&str, ObjectId)]) -> ObjectId {
        let mut content = String::new();
        let mut xdict = lopdf::Dictionary::new();
        for (name, id) in xobjects {
            content.push_str(&format!("/{name} Do\n"));
            xdict.set(*name, Object::Reference(*id));
        }
        let dict = dictionary! {
            "Type" => "XObject",
            "Subtype" => "Form",
            "BBox" => vec![0.into(), 0.into(), 100.into(), 100.into()],
            "Resources" => dictionary! { "XObject" => xdict },
        };
        self.doc.add_object(Stream::new(dict, content.into_bytes()))
    }

    /// A page showing `text` and drawing each XObject.
    pub fn add_page(&mut self, text: &str, xobjects: &[(&str, ObjectId)]) {
        let mut content = format!("BT /F1 12 Tf 72 720 Td ({text}) Tj ET\n");
        let mut xdict = lopdf::Dictionary::new();
        for (name, id) in xobjects {
            content.push_str(&format!("q 100 0 0 100 72 400 cm /{name} Do Q\n"));
            xdict.set(*name, Object::Reference(*id));
        }
        let content_id = self
            .doc
            .add_object(Stream::new(dictionary! {}, content.into_bytes()));
        let page_id = self.doc.add_object(dictionary! {
            "Type" => "Page",
            "Parent" => self.pages_id,
            "MediaBox" => vec![0.into(), 0.into(), 595.into(), 842.into()],
            "Contents" => content_id,
            "Resources" => dictionary! {
                "Font" => dictionary! { "F1" => self.font_id },
                "XObject" => xdict,
            },
        });
        self.kids.push(page_id.into());
    }

    pub fn build(mut self) -> Vec<u8> {
        let count = self.kids.len() as i64;
        self.doc.objects.insert(
            self.pages_id,
            Object::Dictionary(
                dictionary! { "Type" => "Pages", "Kids" => self.kids, "Count" => count },
            ),
        );
        let catalog_id = self
            .doc
            .add_object(dictionary! { "Type" => "Catalog", "Pages" => self.pages_id });
        self.doc.trailer.set("Root", catalog_id);
        let mut out = Vec::new();
        self.doc.save_to(&mut out).expect("save fixture PDF");
        out
    }
}

fn image_dict(width: i64, height: i64) -> lopdf::Dictionary {
    dictionary! { "Type" => "XObject", "Subtype" => "Image", "Width" => width, "Height" => height }
}

pub fn jpeg_stream(width: i64, height: i64) -> Stream {
    let mut dict = image_dict(width, height);
    dict.set("ColorSpace", "DeviceRGB");
    dict.set("BitsPerComponent", 8);
    dict.set("Filter", "DCTDecode");
    Stream::new(dict, JPEG_BYTES.to_vec()).with_compression(false)
}

/// FlateDecode 8-bit pixels in `color_space` ("DeviceRGB", "DeviceGray", "DeviceCMYK", ...).
pub fn flate_stream(width: i64, height: i64, color_space: &str, pixels: &[u8]) -> Stream {
    let mut dict = image_dict(width, height);
    dict.set("ColorSpace", color_space);
    dict.set("BitsPerComponent", 8);
    let mut stream = Stream::new(dict, pixels.to_vec());
    stream.compress().expect("compress pixels");
    assert!(
        stream.dict.has(b"Filter"),
        "fixture pixels must be compressible"
    );
    stream.with_compression(false)
}

/// Claims FlateDecode but holds bytes that are not a zlib stream.
pub fn broken_stream(width: i64, height: i64) -> Stream {
    let mut dict = image_dict(width, height);
    dict.set("ColorSpace", "DeviceRGB");
    dict.set("BitsPerComponent", 8);
    dict.set("Filter", "FlateDecode");
    Stream::new(dict, b"this is not zlib data".to_vec()).with_compression(false)
}

/// `width * height` RGB pixels: a horizontal red gradient with fixed green/blue.
pub fn rgb_pixels(width: usize, height: usize) -> Vec<u8> {
    let mut px = Vec::with_capacity(width * height * 3);
    for _ in 0..height {
        for x in 0..width {
            px.extend_from_slice(&[(x * 16) as u8, 128, 64]);
        }
    }
    px
}

pub fn gray_pixels(width: usize, height: usize) -> Vec<u8> {
    (0..width * height).map(|i| (i % width * 8) as u8).collect()
}

/// The reference fixture used by both core and CLI tests:
/// - page 1: text, a JPEG and a Flate RGB image
/// - page 2: text, the same JPEG again, a Form XObject wrapping a gray image, a broken image
/// - page 3: text, a CMYK image (unsupported colour space)
pub struct Reference {
    pub pdf: Vec<u8>,
    pub jpeg: ObjectId,
    pub rgb: ObjectId,
    pub gray: ObjectId,
    pub broken: ObjectId,
    pub cmyk: ObjectId,
}

pub fn reference_pdf() -> Reference {
    let mut f = Fixture::new();
    let jpeg = f.add_stream(jpeg_stream(2, 2));
    let rgb = f.add_stream(flate_stream(16, 16, "DeviceRGB", &rgb_pixels(16, 16)));
    let gray = f.add_stream(flate_stream(16, 8, "DeviceGray", &gray_pixels(16, 8)));
    let broken = f.add_stream(broken_stream(4, 4));
    let cmyk = f.add_stream(flate_stream(8, 8, "DeviceCMYK", &[0u8; 8 * 8 * 4]));
    let form = f.add_form(&[("Gr", gray)]);
    f.add_page("Hello page one", &[("Im1", jpeg), ("Im2", rgb)]);
    f.add_page(
        "Second page text",
        &[("Im1", jpeg), ("Fm1", form), ("Bad", broken)],
    );
    f.add_page("Third page", &[("Cm", cmyk)]);
    Reference {
        pdf: f.build(),
        jpeg,
        rgb,
        gray,
        broken,
        cmyk,
    }
}

pub fn file_name(id: ObjectId, ext: &str) -> String {
    format!("img-{}-{}.{ext}", id.0, id.1)
}
