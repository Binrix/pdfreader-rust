//! Blatt entry point.
//!
//! The UI follows after the GUI spike (iced or Slint). Until then `blatt` is a
//! small command-line tool on top of the PDF core:
//!
//! ```text
//! blatt file.pdf
//! ```

use std::process::ExitCode;

fn main() -> ExitCode {
    let Some(path) = std::env::args_os().nth(1) else {
        eprintln!("usage: blatt <file.pdf>");
        // Exit code 2 signals a usage error, as is common for CLI tools.
        return ExitCode::from(2);
    };
    let name = path.to_string_lossy().into_owned();

    let data = match std::fs::read(&path) {
        Ok(data) => data,
        Err(e) => {
            eprintln!("{name}: {e}");
            return ExitCode::FAILURE;
        }
    };

    match blatt_pdf::Document::open(data) {
        Ok(doc) => {
            println!("{name}");
            println!("  PDF version  {}", doc.version());
            println!("  startxref    {}", doc.startxref());
            println!("  size         {} bytes", doc.bytes().len());
            if doc.header_offset() > 0 {
                println!("  note         {} bytes before header", doc.header_offset());
            }
            ExitCode::SUCCESS
        }
        Err(e) => {
            eprintln!("{name}: {e}");
            ExitCode::FAILURE
        }
    }
}
