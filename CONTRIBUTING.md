# Contributing

Thanks for helping. Bug reports, fixes and support for more image encodings are all welcome.

## Setup

- Rust stable (1.88 or newer) with `rustfmt` and `clippy`.
- For the WebAssembly crate: `rustup target add wasm32-unknown-unknown` and
  [wasm-pack](https://rustwasm.github.io/wasm-pack/) 0.15.2 (`cargo install wasm-pack --version 0.15.2`).
- Node.js, for the WebAssembly tests.

## Checks

Run these before opening a pull request; CI runs the same ones.

```sh
cargo fmt --check
cargo clippy --all-targets -- -D warnings
cargo test
cargo clippy -p sintaxis-pdf-extract-wasm --target wasm32-unknown-unknown --all-targets -- -D warnings
wasm-pack test --node --release crates/wasm
wasm-pack build crates/wasm --target web
```

`--release` is required for `wasm-pack test`: the unoptimised build has a function with more
locals than WebAssembly engines accept.

Tests generate their PDF fixtures in code; please do the same for new tests instead of committing
PDF files.

## Commits

Use [Conventional Commits](https://www.conventionalcommits.org/): `feat: …`, `fix: …`, `docs: …`,
`test: …`, `refactor: …`, `ci: …`, `chore: …`. Keep each commit focused on one change.

## Reporting issues

Open an issue with:

- the command or API call you ran and the full output, including the manifest warnings;
- what you expected instead;
- a **minimal PDF that reproduces the problem and that you have the right to share publicly**
  (for example one page cut from a document you created, or a file generated for the report).
  Do not attach confidential, personal or third-party documents. If you cannot share a file,
  describe the image (filter, colour space, bits per component) as shown by a tool such as
  `pdfimages -list` or `qpdf --show-object`.

## License

By contributing you agree that your contributions are licensed under the [MIT License](LICENSE).
