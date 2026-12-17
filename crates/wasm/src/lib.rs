//! WebAssembly bindings for `sintaxis-pdf-extract-core`: the same extraction the CLI runs,
//! callable from JavaScript with the PDF bytes, so nothing has to be uploaded.
//!
//! The manifest crosses to JS with the same snake_case shape as the CLI's `manifest.json`.

use std::io;

use js_sys::{Array, Function, Object, Reflect, Uint8Array};
use serde::Serialize;
use serde_wasm_bindgen::Serializer;
use sintaxis_pdf_extract_core::{ExtractError, Manifest};
use wasm_bindgen::prelude::*;

/// `extract(bytes)` → `{ manifest, images: [{ fileName, bytes }] }`.
///
/// Every image is copied into a JS `Uint8Array` as soon as it is found, so the whole set is
/// held by the caller. For large PDFs prefer `extractStreaming`.
#[wasm_bindgen]
pub fn extract(pdf: &[u8]) -> Result<JsValue, JsError> {
    let images = Array::new();
    let manifest = sintaxis_pdf_extract_core::extract(pdf, |file_name, bytes| {
        let image = Object::new();
        set(&image, "fileName", &JsValue::from_str(file_name))?;
        set(&image, "bytes", &Uint8Array::from(bytes))?;
        images.push(&image);
        Ok(())
    })
    .map_err(to_js_error)?;

    let result = Object::new();
    set(&result, "manifest", &to_js(&manifest)?)?;
    set(&result, "images", &images)?;
    Ok(result.into())
}

/// `extractStreaming(bytes, onImage)` → manifest.
///
/// Calls `onImage(fileName, bytes)` once per image, in manifest order, and keeps no image after
/// the call returns. If `onImage` throws, extraction stops and the error is rethrown with the
/// image's file name.
#[wasm_bindgen(js_name = extractStreaming)]
pub fn extract_streaming(pdf: &[u8], on_image: &Function) -> Result<JsValue, JsError> {
    let manifest = sintaxis_pdf_extract_core::extract(pdf, |file_name, bytes| {
        on_image
            .call2(
                &JsValue::NULL,
                &JsValue::from_str(file_name),
                &Uint8Array::from(bytes),
            )
            .map(drop)
            .map_err(js_to_io)
    })
    .map_err(to_js_error)?;
    to_js(&manifest)
}

fn to_js(manifest: &Manifest) -> Result<JsValue, JsError> {
    // JSON-compatible: `None` becomes `null` (not `undefined`), matching manifest.json.
    manifest
        .serialize(&Serializer::json_compatible())
        .map_err(|e| JsError::new(&e.to_string()))
}

fn set(target: &Object, key: &str, value: &JsValue) -> io::Result<()> {
    Reflect::set(target, &JsValue::from_str(key), value)
        .map(drop)
        .map_err(js_to_io)
}

fn js_to_io(err: JsValue) -> io::Error {
    let message = match err.dyn_ref::<js_sys::Error>() {
        Some(e) => String::from(e.message()),
        None => err.as_string().unwrap_or_else(|| format!("{err:?}")),
    };
    io::Error::other(message)
}

fn to_js_error(err: ExtractError) -> JsError {
    JsError::new(&err.to_string())
}
