//! Measures both ways of writing.

use std::fs;
use std::hint::black_box;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Instant;

use blatt_pdf::{Annotation, Changes, Highlight, Original, Rect};
use blatt_render::{CancelToken, PdfFile, Priority, Renderer, TileGrid, TileRequest};
use blatt_render_hayro::HayroRenderer;

use crate::{Result, name};

/// How often to append and open, to name the median.
const RUNS: usize = 11;
/// How often to do what takes longer.
const FEW_RUNS: usize = 3;

pub fn run(files: &[PathBuf]) -> Result<()> {
    println!(
        "| File | MB | Pages | Read original | Append | Open again | Both | With first page | \
         Reorder | KB appended | Rewrite | Delete a page |"
    );
    println!("|---|{}", "---:|".repeat(11));
    let mut rows = Vec::new();
    for path in files {
        let data: Arc<[u8]> = fs::read(path)?.into();
        if let Some((pages, times)) = measure(&data) {
            print!(
                "| {} | {:.1} | {pages} |",
                name(path),
                data.len() as f64 / 1e6
            );
            println!(" {} |", times.map(|time| format!("{time:.2}")).join(" | "));
            rows.push(times);
        }
    }
    let columns = rows[0].len();
    let median = (0..columns).map(|i| {
        let mut column: Vec<f64> = rows.iter().map(|row| row[i]).collect();
        middle(&mut column)
    });
    let median: Vec<_> = median.map(|time| format!("{time:.2}")).collect();
    println!("| Median of {} | | | {} |", rows.len(), median.join(" | "));
    println!("\nAll times are in ms.");
    Ok(())
}

/// Returns the number of pages and the columns from the fourth on, or `None` if nothing can be
/// appended.
fn measure(data: &Arc<[u8]>) -> Option<(usize, [f64; 9])> {
    let renderer = HayroRenderer::with_raster_threads_by_priority(4, 2);
    let read = median(FEW_RUNS, || Original::open(Arc::clone(data)));
    let original = Original::open(Arc::clone(data)).ok()?;
    let pages = original.page_count();
    let mut marked = Changes::none(pages);
    marked.pages[0].annotations = vec![Annotation::Highlight(Highlight {
        areas: vec![Rect {
            x0: 100.0,
            y0: 100.0,
            x1: 300.0,
            y1: 112.0,
        }],
        color: [255, 230, 51],
    })];
    let file = original.append(&marked).ok()?;

    let append = median(RUNS, || original.append(&marked));
    let open = median(RUNS, || renderer.open(&PdfFile::new(Arc::clone(&file))));
    let both = median(RUNS, || {
        let file = original.append(&marked).expect("it has worked before");
        renderer.open(&PdfFile::new(file))
    });
    let drawn = median(FEW_RUNS, || {
        let file = original.append(&marked).expect("it has worked before");
        let doc = renderer.open(&PdfFile::new(file)).ok()?;
        let size = renderer.page_size(&doc, 0).ok()?;
        let request = TileRequest {
            page: 0,
            scale: 1.0,
            edge: TileGrid::whole_page(size, 1.0).edge,
            col: 0,
            row: 0,
            priority: Priority::Visible,
        };
        renderer
            .render_tile(&doc, &request, &CancelToken::new())
            .ok()
    });

    let mut reversed = Changes::none(pages);
    reversed.pages.reverse();
    let reorder = median(FEW_RUNS, || original.append(&reversed));
    let appended = original
        .append(&reversed)
        .map_or(0, |file| file.len() - data.len());
    let rewrite = median(FEW_RUNS, || original.rewrite(&marked));
    let mut fewer = Changes::none(pages);
    let is_only = pages < 2;
    if !is_only {
        fewer.pages.remove(pages / 2);
    }
    let delete = median(FEW_RUNS, || original.rewrite(&fewer));
    let delete = if is_only { f64::NAN } else { delete };
    let appended = appended as f64 / 1e3;
    Some((
        pages,
        [
            read, append, open, both, drawn, reorder, appended, rewrite, delete,
        ],
    ))
}

/// Returns the median time of `work` in ms.
fn median<T>(runs: usize, mut work: impl FnMut() -> T) -> f64 {
    let mut times: Vec<f64> = (0..runs)
        .map(|_| {
            let start = Instant::now();
            let result = black_box(work());
            let time = start.elapsed().as_secs_f64() * 1e3;
            drop(result);
            time
        })
        .collect();
    middle(&mut times)
}

fn middle(values: &mut [f64]) -> f64 {
    values.sort_unstable_by(f64::total_cmp);
    values[values.len() / 2]
}
