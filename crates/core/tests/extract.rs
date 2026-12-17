mod common;

use common::*;
use sintaxis_pdf_extract_core::{ExtractError, Image, ImageFormat, Manifest, extract};

/// Runs `extract` and collects every image the callback receives, in order.
fn run(pdf: &[u8]) -> (Manifest, Vec<(String, Vec<u8>)>) {
    let mut written = Vec::new();
    let manifest = extract(pdf, |name, bytes| {
        written.push((name.to_string(), bytes.to_vec()));
        Ok(())
    })
    .expect("fixture is a readable PDF");
    (manifest, written)
}

fn decode_png(bytes: &[u8]) -> (png::OutputInfo, Vec<u8>) {
    let decoder = png::Decoder::new(std::io::Cursor::new(bytes));
    let mut reader = decoder.read_info().expect("valid PNG header");
    let mut buf = vec![0; reader.output_buffer_size().expect("buffer size")];
    let info = reader.next_frame(&mut buf).expect("valid PNG data");
    buf.truncate(info.buffer_size());
    (info, buf)
}

#[test]
fn text_is_extracted_per_page() {
    let mut f = Fixture::new();
    f.add_page("Alpha first", &[]);
    f.add_page("Beta second", &[]);
    f.add_page("Gamma third", &[]);
    let (manifest, written) = run(&f.build());

    assert_eq!(manifest.page_count, 3);
    let numbers: Vec<u32> = manifest.pages.iter().map(|p| p.page).collect();
    assert_eq!(numbers, [1, 2, 3]);
    for (page, expected) in manifest
        .pages
        .iter()
        .zip(["Alpha first", "Beta second", "Gamma third"])
    {
        assert!(
            page.text.contains(expected),
            "page {} text {:?}",
            page.page,
            page.text
        );
        assert!(page.images.is_empty());
    }
    assert!(manifest.images.is_empty());
    assert!(manifest.warnings.is_empty(), "{:?}", manifest.warnings);
    assert!(written.is_empty());
}

#[test]
fn jpeg_is_copied_verbatim() {
    let r = reference_pdf();
    let (manifest, written) = run(&r.pdf);
    let name = file_name(r.jpeg, "jpg");

    let image = manifest
        .images
        .iter()
        .find(|i| i.file_name == name)
        .expect("jpeg in manifest");
    assert_eq!(
        image,
        &Image {
            file_name: name.clone(),
            format: ImageFormat::Jpg,
            width: 2,
            height: 2,
            byte_size: JPEG_BYTES.len() as u64,
            page: 1,
            pages: vec![1, 2],
        }
    );
    let bytes = &written
        .iter()
        .find(|(n, _)| *n == name)
        .expect("jpeg written")
        .1;
    assert_eq!(bytes.as_slice(), JPEG_BYTES);
}

#[test]
fn flate_rgb_and_gray_are_encoded_as_png() {
    let r = reference_pdf();
    let (manifest, written) = run(&r.pdf);

    for (id, w, h, color, pixels) in [
        (r.rgb, 16, 16, png::ColorType::Rgb, rgb_pixels(16, 16)),
        (r.gray, 16, 8, png::ColorType::Grayscale, gray_pixels(16, 8)),
    ] {
        let name = file_name(id, "png");
        let image = manifest
            .images
            .iter()
            .find(|i| i.file_name == name)
            .expect("png in manifest");
        let bytes = &written
            .iter()
            .find(|(n, _)| *n == name)
            .expect("png written")
            .1;
        assert_eq!(image.format, ImageFormat::Png);
        assert_eq!((image.width, image.height), (w, h));
        assert_eq!(image.byte_size, bytes.len() as u64);
        let (info, decoded) = decode_png(bytes);
        assert_eq!(
            (info.width, info.height, info.color_type, info.bit_depth),
            (w, h, color, png::BitDepth::Eight)
        );
        assert_eq!(decoded, pixels);
    }
}

#[test]
fn shared_image_is_written_once_and_listed_on_each_page() {
    let r = reference_pdf();
    let (manifest, written) = run(&r.pdf);
    let jpg = file_name(r.jpeg, "jpg");
    let rgb = file_name(r.rgb, "png");
    let gray = file_name(r.gray, "png");

    let names: Vec<&str> = written.iter().map(|(n, _)| n.as_str()).collect();
    assert_eq!(names, [jpg.as_str(), rgb.as_str(), gray.as_str()]);
    let manifest_names: Vec<&str> = manifest
        .images
        .iter()
        .map(|i| i.file_name.as_str())
        .collect();
    assert_eq!(manifest_names, names);

    assert_eq!(manifest.pages[0].images, [jpg.clone(), rgb]);
    // The gray image is reached through a nested Form XObject.
    assert_eq!(manifest.pages[1].images, [jpg, gray.clone()]);
    assert!(manifest.pages[2].images.is_empty());
    let gray_entry = manifest
        .images
        .iter()
        .find(|i| i.file_name == gray)
        .unwrap();
    assert_eq!((gray_entry.page, gray_entry.pages.clone()), (2, vec![2]));
}

#[test]
fn broken_and_unsupported_images_become_warnings_and_extraction_continues() {
    let r = reference_pdf();
    let (manifest, _) = run(&r.pdf);

    assert_eq!(manifest.page_count, 3);
    assert!(manifest.pages[2].text.contains("Third page"));
    assert_eq!(manifest.warnings.len(), 2, "{:?}", manifest.warnings);

    let broken = &manifest.warnings[0];
    assert_eq!(broken.page, Some(2));
    assert_eq!(
        broken.object.as_deref(),
        Some(format!("{} {} R", r.broken.0, r.broken.1).as_str())
    );
    assert!(
        broken.message.starts_with("image skipped: "),
        "{}",
        broken.message
    );

    let cmyk = &manifest.warnings[1];
    assert_eq!(cmyk.page, Some(3));
    assert_eq!(
        cmyk.object.as_deref(),
        Some(format!("{} {} R", r.cmyk.0, r.cmyk.1).as_str())
    );
    assert_eq!(
        cmyk.message,
        "image skipped: unsupported color space DeviceCMYK"
    );
}

#[test]
fn non_pdf_input_is_an_error() {
    let mut calls = 0;
    let err = extract(b"just some text, not a PDF", |_, _| {
        calls += 1;
        Ok(())
    })
    .unwrap_err();
    assert!(matches!(err, ExtractError::NotPdf(_)), "{err:?}");
    assert!(err.to_string().starts_with("not a readable PDF: "), "{err}");
    assert_eq!(calls, 0);
}

#[test]
fn sink_failure_stops_extraction() {
    let r = reference_pdf();
    let err = extract(&r.pdf, |_, _| Err(std::io::Error::other("disk full"))).unwrap_err();
    match err {
        ExtractError::Sink {
            file_name: name,
            source,
        } => {
            assert_eq!(name, file_name(r.jpeg, "jpg"));
            assert_eq!(source.to_string(), "disk full");
        }
        other => panic!("unexpected {other:?}"),
    }
}
