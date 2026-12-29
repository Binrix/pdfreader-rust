//! Tells what documents allow, and how long it takes to find out.
//!
//! ```text
//! cargo run --release -p blatt-text --example permissions -- FILE.pdf...
//! ```

use std::time::{Duration, Instant};

use blatt_text::{Permissions, TextDocument};

/// How often to read the permissions of a file, to name the median.
const RUNS: usize = 21;

fn main() {
    println!("| File | MB | Print | Copy | Open | Permissions |");
    println!("|---|---:|---|---|---:|---:|");
    for path in std::env::args().skip(1) {
        let name = std::path::Path::new(&path)
            .file_stem()
            .map_or(path.clone(), |s| s.to_string_lossy().into_owned());
        match row(&path) {
            Ok(row) => println!("| {name} | {row} |"),
            Err(e) => println!("| {name} | Error: {e} |"),
        }
    }
}

fn row(path: &str) -> Result<String, Box<dyn std::error::Error>> {
    let data = std::fs::read(path)?;
    let size = data.len() as f64 / 1e6;
    let start = Instant::now();
    let doc = TextDocument::open(data.into())?;
    let open = start.elapsed();
    let mut times: Vec<Duration> = (0..RUNS)
        .map(|_| {
            let start = Instant::now();
            std::hint::black_box(doc.permissions());
            start.elapsed()
        })
        .collect();
    times.sort_unstable();
    let Permissions { print, copy } = doc.permissions();
    let word = |allowed| if allowed { "yes" } else { "no" };
    Ok(format!(
        "{size:.1} | {} | {} | {:.1} ms | {:.4} ms",
        word(print),
        word(copy),
        open.as_secs_f64() * 1e3,
        times[RUNS / 2].as_secs_f64() * 1e3
    ))
}
