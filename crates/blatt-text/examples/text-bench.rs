//! Measures text extraction, search and navigation reading.
//!
//! ```text
//! cargo run --release -p blatt-text --example text-bench -- [--query WORD] FILE.pdf...
//! ```
//!
//! Prints one Markdown table row per file. Times are wall-clock in ms.

use std::error::Error;
use std::ops::ControlFlow;
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};

use blatt_text::{OutlineItem, PageText, PdfFile, SearchQuery, TextDocument};

fn main() -> Result<(), Box<dyn Error>> {
    let mut args: Vec<String> = std::env::args().skip(1).collect();
    let mut query = "budget".to_owned();
    if let Some(i) = args.iter().position(|a| a == "--query") {
        query = args.get(i + 1).ok_or("--query needs a value")?.clone();
        args.drain(i..i + 2);
    }
    let query = SearchQuery::new(&query).ok_or("blank query")?;
    let threads = thread::available_parallelism().map_or(4, |n| n.get());

    println!(
        "| File | Pages | Open | 1st page | Ø page | of it grouping | Ø page ×{threads} | \
         Chars/page | Words/page | Lines/page | Errors | Matches | Ø search/page | \
         Outline | Outline ms | Labels | Links |"
    );
    println!("|---|{}", "---:|".repeat(16));
    for path in &args {
        let name = std::path::Path::new(path)
            .file_stem()
            .map_or(path.clone(), |s| s.to_string_lossy().into_owned());
        match bench(path, &query, threads) {
            Ok(row) => println!("| {name} | {row} |"),
            Err(e) => println!("| {name} | Error: {e} |"),
        }
    }
    Ok(())
}

fn bench(path: &str, query: &SearchQuery, threads: usize) -> Result<String, Box<dyn Error>> {
    let data: Arc<[u8]> = std::fs::read(path)?.into();

    let t = Instant::now();
    let doc = TextDocument::open(&PdfFile::new(data))?;
    let open = t.elapsed();
    let n = doc.page_count();

    let t = Instant::now();
    let first = doc.page_text(0);
    let first_page = t.elapsed();
    drop(first);

    let (mut chars, mut words, mut lines, mut errors, mut hits) = (0, 0, 0, 0, 0);
    let (mut grouping, mut search) = (Duration::ZERO, Duration::ZERO);
    let t = Instant::now();
    doc.for_each_page_text(0..n, |_, page| {
        match page {
            Ok(page) => {
                chars += page.chars.len();
                words += page.words.len();
                lines += page.lines.len();
                let g = Instant::now();
                let regrouped = PageText::new(
                    page.width,
                    page.height,
                    page.chars.clone(),
                    page.runs.clone(),
                );
                grouping += g.elapsed();
                drop(regrouped);
                let s = Instant::now();
                hits += page.find(query).len();
                search += s.elapsed();
            }
            Err(_) => errors += 1,
        }
        ControlFlow::Continue(())
    });
    // The loop also regrouped and searched every page; report extraction alone.
    let all = t.elapsed().saturating_sub(grouping + search);

    let t = Instant::now();
    let chunk = n.div_ceil(threads).max(1);
    thread::scope(|s| {
        for start in (0..n).step_by(chunk) {
            let doc = &doc;
            s.spawn(move || {
                doc.for_each_page_text(start..(start + chunk).min(n), |_, _| {
                    ControlFlow::Continue(())
                });
            });
        }
    });
    let parallel = t.elapsed();

    let t = Instant::now();
    let outline = doc.outline();
    let labels = doc.page_labels();
    let nav = t.elapsed();
    let links: usize = (0..n).map(|p| doc.links(p).map_or(0, |l| l.len())).sum();

    let per_page = |d: Duration| ms(d) / n.max(1) as f64;
    let avg = |count: usize| count / n.max(1);
    Ok(format!(
        "{n} | {:.1} | {:.1} | {:.2} | {:.2} | {:.2} | {} | {} | {} | {errors} | {hits} | {:.3} | {} | {:.1} | {} | {links}",
        ms(open),
        ms(first_page),
        per_page(all),
        per_page(grouping),
        per_page(parallel),
        avg(chars),
        avg(words),
        avg(lines),
        per_page(search),
        count(&outline),
        ms(nav),
        if labels.is_some() { "yes" } else { "–" },
    ))
}

fn ms(d: Duration) -> f64 {
    d.as_secs_f64() * 1000.0
}

fn count(items: &[OutlineItem]) -> usize {
    items.iter().map(|i| 1 + count(&i.children)).sum()
}
