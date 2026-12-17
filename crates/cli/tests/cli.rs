#[path = "../../core/tests/common/mod.rs"]
mod common;

use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use common::*;
use serde_json::{Value, json};

const BIN: &str = env!("CARGO_BIN_EXE_sintaxis-pdf-extract");

/// A fresh directory under the system temp dir, removed on drop.
struct TempDir(PathBuf);

impl TempDir {
    fn new(tag: &str) -> Self {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let path = std::env::temp_dir().join(format!(
            "sintaxis-pdf-extract-{tag}-{}-{nanos}",
            std::process::id()
        ));
        fs::create_dir_all(&path).unwrap();
        TempDir(path)
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn run(args: &[&Path]) -> Output {
    Command::new(BIN).args(args).output().expect("run CLI")
}

fn text(bytes: &[u8]) -> String {
    String::from_utf8(bytes.to_vec()).unwrap()
}

#[test]
fn help_documents_usage() {
    let out = run(&[Path::new("--help")]);
    assert_eq!(out.status.code(), Some(0));
    let stdout = text(&out.stdout);
    assert!(
        stdout.contains("Usage: sintaxis-pdf-extract <input.pdf> --out <dir>"),
        "{stdout}"
    );
    assert!(stdout.contains("manifest.json"), "{stdout}");
    assert!(stdout.contains("images/"), "{stdout}");
    assert_eq!(text(&out.stderr), "");
}

#[test]
fn extracts_manifest_and_images() {
    let tmp = TempDir::new("ok");
    let r = reference_pdf();
    let input = tmp.0.join("input.pdf");
    fs::write(&input, &r.pdf).unwrap();
    let out_dir = tmp.0.join("out");

    let out = run(&[&input, Path::new("--out"), &out_dir]);

    assert_eq!(out.status.code(), Some(0), "stderr: {}", text(&out.stderr));
    assert_eq!(
        text(&out.stdout),
        format!(
            "wrote {}: 3 pages, 3 images, 2 warnings\n",
            out_dir.join("manifest.json").display()
        )
    );
    assert_eq!(text(&out.stderr), "");

    let jpg = file_name(r.jpeg, "jpg");
    let rgb = file_name(r.rgb, "png");
    let gray = file_name(r.gray, "png");
    let images_dir = out_dir.join("images");
    let mut on_disk: Vec<String> = fs::read_dir(&images_dir)
        .unwrap()
        .map(|e| e.unwrap().file_name().into_string().unwrap())
        .collect();
    on_disk.sort();
    let mut expected = vec![jpg.clone(), rgb.clone(), gray.clone()];
    expected.sort();
    assert_eq!(on_disk, expected);
    assert_eq!(fs::read(images_dir.join(&jpg)).unwrap(), JPEG_BYTES);

    let manifest: Value =
        serde_json::from_slice(&fs::read(out_dir.join("manifest.json")).unwrap()).unwrap();
    assert_eq!(manifest["page_count"], 3);
    let pages = manifest["pages"].as_array().unwrap();
    assert_eq!(pages.len(), 3);
    for (i, (page, needle)) in pages
        .iter()
        .zip(["Hello page one", "Second page text", "Third page"])
        .enumerate()
    {
        assert_eq!(page["page"], i + 1);
        assert!(page["text"].as_str().unwrap().contains(needle), "{page}");
    }
    assert_eq!(pages[0]["images"], json!([jpg, rgb]));
    assert_eq!(pages[1]["images"], json!([jpg, gray]));
    assert_eq!(pages[2]["images"], json!([]));

    let images = manifest["images"].as_array().unwrap();
    assert_eq!(images.len(), 3);
    assert_eq!(
        images[0],
        json!({
            "file_name": jpg, "format": "jpg", "width": 2, "height": 2,
            "byte_size": JPEG_BYTES.len(), "page": 1, "pages": [1, 2]
        })
    );
    for image in images {
        let size = fs::metadata(images_dir.join(image["file_name"].as_str().unwrap()))
            .unwrap()
            .len();
        assert_eq!(image["byte_size"], size);
    }
    assert_eq!(images[1]["format"], "png");
    assert_eq!(
        (images[1]["width"].clone(), images[1]["height"].clone()),
        (json!(16), json!(16))
    );

    let warnings = manifest["warnings"].as_array().unwrap();
    assert_eq!(warnings.len(), 2);
    assert_eq!(warnings[0]["page"], 2);
    assert_eq!(
        warnings[0]["object"],
        format!("{} {} R", r.broken.0, r.broken.1)
    );
    assert_eq!(
        warnings[1],
        json!({
            "page": 3,
            "object": format!("{} {} R", r.cmyk.0, r.cmyk.1),
            "message": "image skipped: unsupported color space DeviceCMYK"
        })
    );
}

#[test]
fn non_pdf_input_exits_non_zero_and_writes_nothing() {
    let tmp = TempDir::new("notpdf");
    let input = tmp.0.join("notes.pdf");
    fs::write(&input, "plain text pretending to be a PDF").unwrap();
    let out_dir = tmp.0.join("out");

    let out = run(&[&input, Path::new("--out"), &out_dir]);

    assert_eq!(out.status.code(), Some(1));
    assert_eq!(text(&out.stdout), "");
    let stderr = text(&out.stderr);
    let prefix = format!("error: {} is not a readable PDF: ", input.display());
    assert!(stderr.starts_with(&prefix), "{stderr}");
    assert!(!out_dir.exists());
}

#[test]
fn missing_out_is_a_usage_error() {
    let tmp = TempDir::new("usage");
    let input = tmp.0.join("input.pdf");
    fs::write(&input, reference_pdf().pdf).unwrap();

    let out = run(&[&input]);

    assert_eq!(out.status.code(), Some(2));
    assert_eq!(text(&out.stdout), "");
    let stderr = text(&out.stderr);
    assert!(
        stderr.starts_with("error: missing --out <dir>\n"),
        "{stderr}"
    );
    assert!(
        stderr.contains("Usage: sintaxis-pdf-extract <input.pdf> --out <dir>"),
        "{stderr}"
    );
}
