# sintaxis-pdf-extract-wasm

WebAssembly build of the `sintaxis-pdf-extract` core: give it the bytes of a PDF and get back the
per-page text, the native embedded images and a manifest, entirely in the browser (or Node). The
PDF never leaves the machine.

## Build

Requires the `wasm32-unknown-unknown` target and [wasm-pack](https://rustwasm.github.io/wasm-pack/):

```sh
rustup target add wasm32-unknown-unknown
cargo install wasm-pack

wasm-pack build crates/wasm --target web                           # ES module for browsers -> crates/wasm/pkg/
wasm-pack build crates/wasm --target nodejs --out-dir pkg-node     # CommonJS for Node
wasm-pack build crates/wasm --target bundler --out-dir pkg-bundler # webpack / Vite
```

## Test

```sh
wasm-pack test --node --release crates/wasm
```

`--release` is required: the unoptimised debug build contains a function with more locals than
WebAssembly engines accept.

## JavaScript API

### `extract(bytes: Uint8Array): { manifest, images }`

Returns the manifest plus every image as `{ fileName, bytes: Uint8Array }`, in manifest order.
All images are held in memory at once, so use it for small and medium PDFs.

```js
import init, { extract } from "./pkg/sintaxis_pdf_extract_wasm.js";

await init();
const file = document.querySelector("input[type=file]").files[0];
const { manifest, images } = extract(new Uint8Array(await file.arrayBuffer()));

console.log(manifest.page_count, manifest.pages[0].text);
for (const { fileName, bytes } of images) {
  const url = URL.createObjectURL(new Blob([bytes]));
  // fileName is e.g. "img-12-0.jpg"; its format, size and pages are in manifest.images
}
```

### `extractStreaming(bytes: Uint8Array, onImage: (fileName, bytes) => void): manifest`

Calls `onImage` once per image as soon as it is extracted and keeps nothing afterwards, so a page
can save, upload or display images without holding them all. Returns the manifest. If `onImage`
throws, extraction stops and the call throws `cannot store image <fileName>: <message>`.

```js
import init, { extractStreaming } from "./pkg/sintaxis_pdf_extract_wasm.js";

await init();
const manifest = extractStreaming(pdfBytes, (fileName, bytes) => {
  zip.file(`images/${fileName}`, bytes);
});
zip.file("manifest.json", JSON.stringify(manifest, null, 2));
```

`onImage` is called synchronously; an `async` callback is not awaited.

### Manifest

Same shape as the CLI's `manifest.json`:

```json
{
  "page_count": 2,
  "pages": [{ "page": 1, "text": "…", "images": ["img-12-0.jpg"] }],
  "images": [
    {
      "file_name": "img-12-0.jpg",
      "format": "jpg",
      "width": 1700,
      "height": 2200,
      "byte_size": 412345,
      "page": 1,
      "pages": [1, 2]
    }
  ],
  "warnings": [{ "page": 2, "object": "15 0 R", "message": "…" }]
}
```

`format` is `"jpg"` (DCTDecode, copied verbatim), `"jp2"` (JPXDecode, copied verbatim) or `"png"`
(raw/Flate pixels re-encoded losslessly). Missing `page`/`object` in a warning are `null`.

### Errors

Both functions throw an `Error` whose message starts with `not a readable PDF:` when the input
cannot be parsed. Broken pages or images do not throw; they appear in `manifest.warnings`.

## Limitations

- The whole PDF must be in memory as one `Uint8Array`, and extraction runs synchronously on the
  calling thread; run it in a Web Worker to keep a page responsive.
- Same image limits as the CLI: Indexed/CMYK/Lab colour spaces, non-8-bit images, image masks
  and CCITT/JBIG2 streams are skipped with a warning; soft masks and `/Decode` are ignored.
