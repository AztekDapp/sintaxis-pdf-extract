# sintaxis-pdf-extract

Extract the native embedded images and the per-page text from large PDFs. Rust core, command-line
tool and WebAssembly build — the same extractor runs in the browser without uploading the PDF.

It is an extractor, not a viewer or renderer: images come out as the bytes that are stored inside
the PDF (JPEG stays JPEG, JPEG 2000 stays JPEG 2000), never as screenshots of rendered pages.

- **Per-page text** and **native images** with a JSON manifest that links them.
- **Original encoding when possible**: DCTDecode → `.jpg` and JPXDecode → `.jp2` are copied
  verbatim; raw/Flate pixels are re-encoded losslessly as `.png`.
- **Deduplicated**: an image used on several pages is written once and referenced from each page.
- **Fault tolerant**: a corrupt page or image becomes a warning in the manifest and extraction
  continues; only an unreadable file is an error.
- **One image at a time**: each image is written as soon as it is found and then dropped, so
  decoded images do not pile up in memory.
- **No native dependencies**: pure Rust (built on [lopdf](https://crates.io/crates/lopdf)), so the
  same core compiles to `wasm32-unknown-unknown`.

## Install

Build from source with a Rust toolchain (1.88 or newer):

```sh
git clone https://github.com/AztekDapp/sintaxis-pdf-extract
cd sintaxis-pdf-extract
cargo install --path crates/cli
```

or just `cargo build --release` and use `target/release/sintaxis-pdf-extract`.

## Command line

```sh
sintaxis-pdf-extract input.pdf --out out/
```

```
wrote out/manifest.json: 2 pages, 1 images, 1 warnings
```

It writes:

- `out/manifest.json` — pages (page number, text, image file names), images (file name, format,
  width, height, byte size, first page and every page that uses it) and warnings.
- `out/images/` — each embedded image once, named `img-<object number>-<generation>.<ext>`.

Exit codes: `0` success (warnings included), `1` unreadable PDF or write failure, `2` usage error.

Example `manifest.json`:

```json
{
  "page_count": 2,
  "pages": [
    {
      "page": 1,
      "text": "Chapter 1\nIntroduction",
      "images": [
        "img-12-0.jpg"
      ]
    },
    {
      "page": 2,
      "text": "Chapter 2",
      "images": [
        "img-12-0.jpg"
      ]
    }
  ],
  "images": [
    {
      "file_name": "img-12-0.jpg",
      "format": "jpg",
      "width": 1700,
      "height": 2200,
      "byte_size": 412345,
      "page": 1,
      "pages": [
        1,
        2
      ]
    }
  ],
  "warnings": [
    {
      "page": 2,
      "object": "15 0 R",
      "message": "…"
    }
  ]
}
```

`format` is `"jpg"`, `"jp2"` or `"png"`. `page` and `object` in a warning are `null` when the
problem is not tied to one page or object.

## JavaScript / WebAssembly

`crates/wasm` exposes `extract(bytes)` and `extractStreaming(bytes, onImage)` to JavaScript. The
PDF is read from a `Uint8Array` in the browser (or Node) and never leaves the machine; the result
is the same manifest plus the image bytes.

```js
import init, { extract } from "./pkg/sintaxis_pdf_extract_wasm.js";

await init();
const { manifest, images } = extract(new Uint8Array(await file.arrayBuffer()));
```

Build instructions, the full API, error handling and limits are in
[crates/wasm/README.md](crates/wasm/README.md).

## Rust library

`crates/core` (`sintaxis-pdf-extract-core`) takes the PDF as `&[u8]`, never touches the
filesystem, and hands each image to a callback:

```rust
let manifest = sintaxis_pdf_extract_core::extract(&pdf_bytes, |file_name, bytes| {
    std::fs::write(file_name, bytes)
})?;
```

## Supported images and known limits

| Stream | Output |
| --- | --- |
| DCTDecode (JPEG) | `.jpg`, copied verbatim |
| JPXDecode (JPEG 2000) | `.jp2`, copied verbatim |
| Raw or Flate (and other lossless filters), 8 bits per component, DeviceGray / DeviceRGB or ICCBased with 1 or 3 components | `.png`, lossless |

Not supported in v1 (the image is skipped and a warning is added to the manifest):

- Indexed, CMYK and Lab colour spaces.
- Images that are not 8 bits per component.
- Image masks.
- CCITT and JBIG2 streams (common in scanned black-and-white documents).
- Other filters chained before DCTDecode/JPXDecode.

Also:

- Soft masks (`/SMask`) and `/Decode` arrays are ignored, so transparency and inverted decode
  ranges are not applied.
- The whole PDF is held in memory as one buffer (decoded images are not).
- No OCR: scanned pages give their image, but no text unless the PDF has a text layer.
- In WebAssembly, extraction runs synchronously; use a Web Worker to keep a page responsive.

## How it compares

Each tool below is mature and widely used; pick by what you need.

- **pdfimages / pdftotext (Poppler)** — the reference command-line tools for the same job, with
  broader image support (including CCITT/JBIG2 and CMYK). GPL-licensed C++ with native
  dependencies; embedding it brings GPL obligations, and running it in a browser needs a separate
  WebAssembly port.
- **PyMuPDF (MuPDF)** — fast, very complete Python bindings for rendering, text and image
  extraction. AGPL-licensed (commercial licence available from Artifex).
- **Docling / Marker** — document-understanding pipelines that use ML models for layout, tables
  and OCR and output Markdown/JSON. Much richer structure, but heavier: Python, model weights and
  ideally a GPU.
- **sintaxis-pdf-extract** — narrower scope (native images + per-page text), MIT-licensed, no
  native or ML dependencies, and runs client-side in the browser via WebAssembly.

## Roadmap

- OCR for scanned pages.
- CMYK and Indexed colour spaces.
- Applying soft masks (`/SMask`).
- Lower memory use for very large files (avoid holding the whole PDF buffer).

## Contributing

See [CONTRIBUTING.md](CONTRIBUTING.md).

## License

[MIT](LICENSE)

## Built by Sintaxis — https://sintaxis.tech

sintaxis-pdf-extract is built and maintained by [Sintaxis](https://sintaxis.tech).
