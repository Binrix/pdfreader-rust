//! Prints a PDF file with “Microsoft Print to PDF”, without any dialog, and tells how long it took.
//!
//! ```text
//! cargo run --release -p blatt-print --example to-pdf -- in.pdf out.pdf [first last]
//! ```

#[cfg(windows)]
fn main() {
    use std::sync::Arc;
    use std::time::Instant;

    use blatt_print::{Copies, Selection, Target, WindowsPrinter, print, sides};
    use blatt_render::{CancelToken, Renderer};
    use blatt_render_hayro::HayroRenderer;

    let args: Vec<String> = std::env::args().skip(1).collect();
    let [from, to, range @ ..] = args.as_slice() else {
        eprintln!("usage: to-pdf in.pdf out.pdf [first last]");
        std::process::exit(2);
    };
    let renderer = HayroRenderer::with_raster_threads(2);
    let data: Arc<[u8]> = std::fs::read(from).expect("cannot read the file").into();
    let count = {
        let doc = renderer.open(Arc::clone(&data)).expect("cannot open it");
        renderer.page_count(&doc)
    };
    let selection = match range {
        [first, last] => {
            let page = |text: &String| text.parse::<u32>().expect("not a page") - 1;
            Selection::Ranges(vec![(page(first), page(last))])
        }
        _ => Selection::All,
    };
    let pages = selection.pages(count);
    let output = std::path::absolute(to).expect("not a path");
    let target = Target::named("Microsoft Print to PDF").expect("no such printer");

    let start = Instant::now();
    let printer = WindowsPrinter::start(&target, from, Some(&output)).expect("cannot start");
    let printed = print(
        &renderer,
        &data,
        sides(&pages, Copies::ONE, false),
        printer,
        &CancelToken::new(),
        |_| {},
    );
    let took = start.elapsed();
    let per_page = took.as_secs_f64() * 1000.0 / pages.len().max(1) as f64;
    println!(
        "{printed:?}, {:.1} s, {per_page:.0} ms per page",
        took.as_secs_f64()
    );
}

#[cfg(not(windows))]
fn main() {
    eprintln!("Blatt prints only on Windows yet.");
}
