//! Tells what documents allow, and how long it takes to find out.
//!
//! ```text
//! cargo run --release -p blatt-text --example permissions -- [--password TEXT] FILE.pdf...
//! ```

use std::time::{Duration, Instant};

use blatt_text::{PdfFile, Permissions, TextDocument};

/// How often to read the permissions of a file, to name the median.
const RUNS: usize = 21;

fn main() {
    println!(
        "| File | MB | Print | Copy | Arrange pages | Annotate | Fill in forms | Open | Permissions |"
    );
    println!("|---|---:|---|---|---|---|---|---:|---:|");
    let mut args = std::env::args().skip(1).peekable();
    let password = args.next_if(|arg| arg == "--password");
    let password = password.and_then(|_| args.next()).unwrap_or_default();
    for path in args {
        let name = std::path::Path::new(&path)
            .file_stem()
            .map_or(path.clone(), |s| s.to_string_lossy().into_owned());
        match row(&path, &password) {
            Ok(row) => println!("| {name} | {row} |"),
            Err(e) => println!("| {name} | Error: {e} |"),
        }
    }
}

fn row(path: &str, password: &str) -> Result<String, Box<dyn std::error::Error>> {
    let data = std::fs::read(path)?;
    let size = data.len() as f64 / 1e6;
    let file = PdfFile::new(data).with_password(password);
    let start = Instant::now();
    let doc = TextDocument::open(&file)?;
    let open = start.elapsed();
    let mut times: Vec<Duration> = (0..RUNS)
        .map(|_| {
            let start = Instant::now();
            std::hint::black_box(doc.permissions());
            start.elapsed()
        })
        .collect();
    times.sort_unstable();
    let Permissions {
        print,
        copy,
        arrange,
        annotate,
        fill,
    } = doc.permissions();
    let word = |allowed| if allowed { "yes" } else { "no" };
    Ok(format!(
        "{size:.1} | {} | {} | {} | {} | {} | {:.1} ms | {:.4} ms",
        word(print),
        word(copy),
        word(arrange),
        word(annotate),
        word(fill),
        open.as_secs_f64() * 1e3,
        times[RUNS / 2].as_secs_f64() * 1e3
    ))
}
