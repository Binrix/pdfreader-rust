//! Measures what selecting with the mouse needs of a page.
//!
//! ```text
//! cargo run --release -p blatt-text --example select-bench -- FILE.pdf...
//! ```
//!
//! Prints one Markdown table row per file, with the mean over its pages and
//! the most any page takes. Times are in µs.

use std::error::Error;
use std::hint::black_box;
use std::ops::ControlFlow;
use std::sync::Arc;
use std::time::Instant;

use blatt_text::{PdfFile, Point, SelectableText, TextDocument};

/// Pages read of each file, spread over all of it.
const PAGES: usize = 40;
/// Points looked up per page, in a grid that reaches a little past it.
const GRID: usize = 40;

/// Mean and maximum of a measured value.
#[derive(Default)]
struct Spread {
    sum: f64,
    max: f64,
    count: usize,
}

impl Spread {
    fn add(&mut self, value: f64) {
        self.sum += value;
        self.max = self.max.max(value);
        self.count += 1;
    }

    fn show(&self, digits: usize) -> String {
        let mean = self.sum / self.count.max(1) as f64;
        format!("{mean:.digits$} / {:.digits$}", self.max)
    }
}

fn main() {
    println!(
        "| File | Characters | Lines | Areas | KB | Prepare | Nearest place | `char_at` | Areas of the page | Copy | \
         Soft hyphens | Plain hyphens at line ends | Unknown |"
    );
    println!("|---|{}", "---:|".repeat(12));
    for path in std::env::args().skip(1) {
        let name = std::path::Path::new(&path).file_stem();
        let name = name.map_or_else(|| path.clone(), |s| s.to_string_lossy().into_owned());
        match bench(&path) {
            Ok(row) => println!("| {name} | {row} |"),
            Err(e) => println!("| {name} | Error: {e} |"),
        }
    }
}

fn bench(path: &str) -> Result<String, Box<dyn Error>> {
    let data: Arc<[u8]> = std::fs::read(path)?.into();
    let doc = TextDocument::open(&PdfFile::new(data))?;
    let mut columns: [Spread; 9] = Default::default();
    let (mut soft, mut plain, mut unknown, mut chars) = (0, 0, 0, 0);
    let step = doc.page_count().div_ceil(PAGES).max(1);
    doc.for_each_page_text((0..doc.page_count()).step_by(step), |_, page| {
        let Ok(page) = page else {
            return ControlFlow::Continue(());
        };
        let start = Instant::now();
        let text = SelectableText::new(page);
        let prepare = micros(start);
        let page = text.page();
        let all = 0..page.chars.len();

        let points: Vec<Point> = (0..GRID * GRID)
            .map(|i| Point {
                x: page.width * ((i % GRID) as f32 / GRID as f32 * 1.1 - 0.05),
                y: page.height * ((i / GRID) as f32 / GRID as f32 * 1.1 - 0.05),
            })
            .collect();
        let start = Instant::now();
        points.iter().for_each(|&p| {
            black_box(text.caret_at(p));
        });
        let nearest = micros(start) / points.len() as f64;
        let start = Instant::now();
        points.iter().for_each(|&p| {
            black_box(page.char_at(p));
        });
        let char_at = micros(start) / points.len() as f64;

        let start = Instant::now();
        let areas = text.areas(all.clone());
        let marking = micros(start);
        let start = Instant::now();
        let excerpt = text.excerpt(all.clone());
        let copying = micros(start);

        let values = [
            all.len() as f64,
            page.lines.len() as f64,
            areas.len() as f64,
            text.size() as f64 / 1024.0,
            prepare,
            nearest,
            char_at,
            marking,
            copying,
        ];
        for (column, value) in columns.iter_mut().zip(values) {
            column.add(value);
        }
        soft += page.chars.iter().filter(|c| c.c == '\u{AD}').count();
        plain += excerpt
            .text
            .lines()
            .filter(|l| l.len() > 1 && l.ends_with('-'))
            .count();
        unknown += excerpt.unknown;
        chars += excerpt.chars;
        ControlFlow::Continue(())
    });
    let digits = [0, 0, 0, 0, 0, 2, 2, 1, 0];
    let shown: Vec<String> = columns
        .iter()
        .zip(digits)
        .map(|(c, digits)| c.show(digits))
        .collect();
    let unknown = unknown as f64 * 100.0 / f64::max(chars as f64, 1.0);
    Ok(format!(
        "{} | {soft} | {plain} | {unknown:.0} %",
        shown.join(" | ")
    ))
}

fn micros(start: Instant) -> f64 {
    start.elapsed().as_secs_f64() * 1e6
}
