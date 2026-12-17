//! Runs the JS-facing API inside a real wasm runtime: `wasm-pack test --node crates/wasm`.
#![cfg(target_arch = "wasm32")]

#[path = "../../core/tests/common/mod.rs"]
mod common;

use common::{JPEG_BYTES, file_name, reference_pdf};
use js_sys::{Array, Function, Reflect, Uint8Array};
use sintaxis_pdf_extract_wasm::{extract, extract_streaming};
use wasm_bindgen::{JsCast, JsValue};
use wasm_bindgen_test::wasm_bindgen_test;

fn get(value: &JsValue, key: &str) -> JsValue {
    Reflect::get(value, &JsValue::from_str(key)).unwrap()
}

fn string(value: &JsValue, key: &str) -> String {
    get(value, key).as_string().unwrap()
}

fn number(value: &JsValue, key: &str) -> f64 {
    get(value, key).as_f64().unwrap()
}

fn array(value: &JsValue, key: &str) -> Array {
    get(value, key).dyn_into().unwrap()
}

fn error_message(err: JsValue) -> String {
    string(&err, "message")
}

/// Checks the manifest of the reference fixture as seen from JavaScript and returns its
/// image file names in order.
fn check_manifest(manifest: &JsValue) -> Vec<String> {
    assert_eq!(number(manifest, "page_count"), 3.0);
    let pages = array(manifest, "pages");
    assert_eq!(pages.length(), 3);
    for (i, expected) in ["Hello page one", "Second page text", "Third page"]
        .iter()
        .enumerate()
    {
        let page = pages.get(i as u32);
        assert_eq!(number(&page, "page"), (i + 1) as f64);
        let text = string(&page, "text");
        assert!(text.contains(expected), "page {} text {text:?}", i + 1);
    }
    // Broken and CMYK images are skipped with warnings; `page` is a number, not undefined.
    let warnings = array(manifest, "warnings");
    assert_eq!(warnings.length(), 2);
    assert!(get(&warnings.get(0), "page").as_f64().is_some());

    array(manifest, "images")
        .iter()
        .map(|image| string(&image, "file_name"))
        .collect()
}

#[wasm_bindgen_test]
fn extract_returns_manifest_and_images() {
    let r = reference_pdf();
    let result = extract(&r.pdf).map_err(JsValue::from).unwrap();
    let manifest = get(&result, "manifest");
    let names = check_manifest(&manifest);
    assert_eq!(
        names,
        [
            file_name(r.jpeg, "jpg"),
            file_name(r.rgb, "png"),
            file_name(r.gray, "png")
        ]
    );

    let images = array(&result, "images");
    assert_eq!(images.length(), 3);
    let manifest_images = array(&manifest, "images");
    for (i, name) in names.iter().enumerate() {
        let image = images.get(i as u32);
        assert_eq!(&string(&image, "fileName"), name);
        let bytes: Uint8Array = get(&image, "bytes").dyn_into().unwrap();
        let size = number(&manifest_images.get(i as u32), "byte_size");
        assert_eq!(bytes.length() as f64, size, "{name}");
    }
    let jpeg: Uint8Array = get(&images.get(0), "bytes").dyn_into().unwrap();
    assert_eq!(jpeg.to_vec(), JPEG_BYTES);
}

#[wasm_bindgen_test]
fn extract_streaming_passes_each_image_to_callback() {
    let r = reference_pdf();
    let received = Array::new();
    let on_image =
        Function::new_with_args("fileName, bytes", "this.push([fileName, bytes])").bind0(&received);
    let manifest = extract_streaming(&r.pdf, &on_image)
        .map_err(JsValue::from)
        .unwrap();
    let names = check_manifest(&manifest);
    assert!(
        get(&manifest, "manifest").is_undefined(),
        "returns the manifest itself"
    );

    assert_eq!(received.length(), 3);
    let manifest_images = array(&manifest, "images");
    for (i, name) in names.iter().enumerate() {
        let call: Array = received.get(i as u32).dyn_into().unwrap();
        assert_eq!(&call.get(0).as_string().unwrap(), name);
        let bytes: Uint8Array = call.get(1).dyn_into().unwrap();
        let size = number(&manifest_images.get(i as u32), "byte_size");
        assert_eq!(bytes.length() as f64, size, "{name}");
    }
}

#[wasm_bindgen_test]
fn throwing_callback_stops_extraction() {
    let r = reference_pdf();
    let calls = Array::new();
    let on_image = Function::new_with_args(
        "fileName",
        "this.push(fileName); throw new Error('disk full')",
    )
    .bind0(&calls);
    let err = extract_streaming(&r.pdf, &on_image).unwrap_err();
    let message = error_message(err.into());
    let first = file_name(r.jpeg, "jpg");
    assert_eq!(message, format!("cannot store image {first}: disk full"));
    assert_eq!(calls.length(), 1, "no image after the failing one");
}

#[wasm_bindgen_test]
fn non_pdf_input_is_an_error() {
    let err = extract(b"definitely not a pdf").unwrap_err();
    let message = error_message(err.into());
    assert!(
        message.starts_with("not a readable PDF"),
        "unexpected error {message:?}"
    );
}
