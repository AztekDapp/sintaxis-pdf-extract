use std::ffi::OsString;
use std::fs;
use std::path::PathBuf;
use std::process::ExitCode;

use sintaxis_pdf_extract_core::{ExtractError, extract};

const USAGE: &str = "\
sintaxis-pdf-extract: extract per-page text and native embedded images from a PDF.

Usage: sintaxis-pdf-extract <input.pdf> --out <dir>

Writes:
  <dir>/manifest.json  pages (page number, text, images), images (file name, format,
                       width, height, byte size, pages) and warnings
  <dir>/images/        each embedded image once, in its original encoding when possible
                       (DCTDecode -> .jpg, JPXDecode -> .jp2, Flate/raw pixels -> .png)

Corrupt pages or images are recorded as warnings and extraction continues.
Exit codes: 0 success, 1 unreadable PDF or write failure, 2 usage error.

Options:
  --out <dir>   output directory (created if missing)
  -h, --help    print this help
  -V, --version print the version
";

enum Command {
    Help,
    Version,
    Run { input: PathBuf, out: PathBuf },
}

fn parse(args: impl IntoIterator<Item = OsString>) -> Result<Command, String> {
    let mut args = args.into_iter();
    let mut input = None;
    let mut out = None;
    while let Some(arg) = args.next() {
        match arg.to_str() {
            Some("-h" | "--help") => return Ok(Command::Help),
            Some("-V" | "--version") => return Ok(Command::Version),
            Some("--out") => out = Some(args.next().ok_or("--out needs a directory")?.into()),
            Some(flag) if flag.starts_with('-') && flag.len() > 1 => {
                return Err(format!("unknown option {flag}"));
            }
            _ if input.is_none() => input = Some(PathBuf::from(arg)),
            _ => return Err(format!("unexpected argument {}", arg.to_string_lossy())),
        }
    }
    let input = input.ok_or("missing <input.pdf>")?;
    let out = out.ok_or("missing --out <dir>")?;
    Ok(Command::Run { input, out })
}

fn main() -> ExitCode {
    let (input, out) = match parse(std::env::args_os().skip(1)) {
        Ok(Command::Help) => {
            print!("{USAGE}");
            return ExitCode::SUCCESS;
        }
        Ok(Command::Version) => {
            println!("sintaxis-pdf-extract {}", env!("CARGO_PKG_VERSION"));
            return ExitCode::SUCCESS;
        }
        Ok(Command::Run { input, out }) => (input, out),
        Err(message) => {
            eprint!("error: {message}\n\n{USAGE}");
            return ExitCode::from(2);
        }
    };
    match run(&input, &out) {
        Ok(()) => ExitCode::SUCCESS,
        Err(message) => {
            eprintln!("error: {message}");
            ExitCode::FAILURE
        }
    }
}

fn run(input: &std::path::Path, out: &std::path::Path) -> Result<(), String> {
    let pdf = fs::read(input).map_err(|e| format!("cannot read {}: {e}", input.display()))?;
    let images_dir = out.join("images");
    let create_images_dir = || fs::create_dir_all(&images_dir);

    // The output directory is created only once the input parsed, so a non-PDF leaves nothing behind.
    let mut dir_ready = false;
    let manifest = extract(&pdf, |file_name, bytes| {
        if !dir_ready {
            create_images_dir()?;
            dir_ready = true;
        }
        fs::write(images_dir.join(file_name), bytes)
    })
    .map_err(|e| match e {
        ExtractError::NotPdf(reason) => {
            format!("{} is not a readable PDF: {reason}", input.display())
        }
        ExtractError::Sink { file_name, source } => {
            format!(
                "cannot write {}: {source}",
                images_dir.join(file_name).display()
            )
        }
    })?;

    create_images_dir().map_err(|e| format!("cannot create {}: {e}", images_dir.display()))?;
    let manifest_path = out.join("manifest.json");
    let json = serde_json::to_vec_pretty(&manifest)
        .map_err(|e| format!("cannot serialise manifest: {e}"))?;
    fs::write(&manifest_path, json)
        .map_err(|e| format!("cannot write {}: {e}", manifest_path.display()))?;

    println!(
        "wrote {}: {} pages, {} images, {} warnings",
        manifest_path.display(),
        manifest.page_count,
        manifest.images.len(),
        manifest.warnings.len()
    );
    Ok(())
}
