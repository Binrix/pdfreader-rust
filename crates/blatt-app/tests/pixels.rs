//! Runs Blatt in a real window and compares every frame it draws.
//!
//! Needs a desktop with OpenGL and takes about two minutes, so it only runs on request:
//!
//! ```text
//! cargo test --release -p blatt-app --features pixel-check --test pixels -- --ignored
//! ```

use std::path::Path;
use std::process::Command;
use std::sync::Arc;

/// Pages of changing size full of bars, so that every misplaced tile shows, with
/// some text to search for. A few lines overlap, and some reach past the page.
fn striped_pdf(pages: usize) -> Arc<[u8]> {
    let sizes = [(595.0, 842.0), (842.0, 595.0), (420.0, 595.0)];
    pdf(pages, sizes, |page, width, height| {
        let bars: String = (0..height as usize / 9)
            .map(|i| {
                let shade = (i * 7 + page) % 10;
                let start = 20 + (i * 13) % 60;
                format!(
                    "0.{shade} 0.2 0.{} rg {start} {} 300 5 re f\n",
                    9 - shade,
                    i * 9
                )
            })
            .collect();
        let odd_lines: String = [(90.0, 408), (90.0, 401), (width - 60.0, 300), (-30.0, 200)]
            .map(|(x, y)| format!("1 0 0 1 {x} {y} Tm (These letters are elsewhere) Tj\n"))
            .concat();
        format!("{bars}BT 0 g /F 14 Tf\n{}{odd_lines}ET", lines())
    })
}

/// Black pages of sizes that are no whole pixels at any zoom, with text away from the edges.
fn black_pdf(pages: usize) -> Arc<[u8]> {
    let sizes = [(595.276, 841.89), (841.89, 595.276), (419.53, 595.276)];
    pdf(pages, sizes, |_, _, _| {
        format!("0 g -9 -9 999 999 re f BT 0.1 g /F 14 Tf\n{}ET", lines())
    })
}

/// Lines of text that end well inside every page.
fn lines() -> String {
    (1..12)
        .map(|i| {
            format!(
                "1 0 0 1 90 {} Tm (Here the {i}th line meets the bars) Tj\n",
                i * 45
            )
        })
        .collect()
}

/// Two fields of a form on every page, one to write in and one to tick. They are not in the list of the
/// form, so they have a picture only once somebody has filled them in.
///
/// They are yellow, which nobody takes for paper that shines through at the edge of a page.
fn fields(page: usize, width: f64) -> String {
    let (left, looks) = (width / 2.0, "/MK << /BC [0 0.4 0] /BG [1 1 0] >>");
    format!(
        "<< /Subtype /Widget /FT /Tx /T (text {page}) /Rect [{left} 64 {} 84] /F 4 {looks} \
         /DA (/Helv 12 Tf 0 g) >> \
         << /Subtype /Widget /FT /Btn /T (box {page}) /Rect [{left} 40 {} 56] /F 4 {looks} >>",
        left + 120.0,
        left + 16.0
    )
}

/// A document with pages of `sizes` in turn; `content` gets the page and its size.
fn pdf(
    pages: usize,
    sizes: [(f64, f64); 3],
    content: impl Fn(usize, f64, f64) -> String,
) -> Arc<[u8]> {
    blatt_testkit::pdf::document((0..pages).map(|page| {
        let (width, height) = sizes[page % 3];
        let rotate = if page % 4 == 3 { 90 } else { 0 };
        // The upper half of every page leads to another one, a strip below it to the web.
        let (middle, next) = (height / 2.0, (page + 1) % pages);
        // These have no picture of their own. Nobody has written about the highlight, so it can be
        // deleted without a question, which would cover everything.
        let bare = "<< /Subtype /Text /Rect [30 20 50 40] /Contents (A note) >> \
                    << /Subtype /Highlight /Rect [90 45 300 60] >>";
        let entries = format!(
            "/MediaBox [0 0 {width} {height}] /Rotate {rotate} /Annots [\
             << /Subtype /Link /Rect [0 {middle} {width} {height}] /Dest [{next} /XYZ 0 300 0] >> \
             << /Subtype /Link /Rect [0 {} {width} {middle}] \
                /A << /S /URI /URI (https://example.org/a/page/on/the/web) >> >> {bare} {}]",
            middle - 90.0,
            fields(page, width)
        );
        (entries, content(page, width, height))
    }))
}

/// Runs the check with settings that start at a zoom of `percent` and returns its report.
///
/// Reading begins at the upper edge of `page`, counted from 1, and a bit further down.
///
/// `arrangement` holds further lines of the settings. The script goes through every
/// arrangement, but most of it runs in this one.
fn check(folder: &Path, pdf: &Path, percent: u32, page: u32, arrangement: &str) -> String {
    let recent = format!(
        "file = {}\npage = {page}\ncorner = {page}, 0, 100\n",
        pdf.display()
    );
    // Where the settings are on Windows, macOS and Linux.
    for place in ["Blatt", "Library/Application Support/Blatt", "blatt"] {
        let place = folder.join(place);
        std::fs::create_dir_all(&place).unwrap();
        let settings = format!("zoom = {percent}\n{arrangement}");
        std::fs::write(place.join("settings.txt"), settings).unwrap();
        std::fs::write(place.join("recent.txt"), &recent).unwrap();
    }
    let output = Command::new(env!("CARGO_BIN_EXE_blatt"))
        .arg("--check-pixels")
        .arg(pdf)
        // The settings of the user stay as they are.
        .env("APPDATA", folder)
        .env("HOME", folder)
        .env("XDG_CONFIG_HOME", folder)
        .output()
        .expect("Blatt should start");
    let report = String::from_utf8_lossy(&output.stdout);
    println!("start at {percent} %: {report}");
    assert!(output.status.success(), "start at {percent} %: {report}");
    let first = format!("first page {page}\n");
    assert!(report.replace('\r', "").contains(&first), "{report}");
    // Measuring leaves the list alone.
    let list = std::fs::read_to_string(folder.join("Blatt/recent.txt")).unwrap();
    assert_eq!(list, recent);
    // Both ways to draw them have to be seen, for matches as well as for selected text, or
    // part of the test is missing.
    for (name, kinds) in [
        ("HIGHLIGHTS", 2),
        ("SELECTION", 2),
        ("MIXED", 1),
        ("TARGETS", 1),
        ("MARKINGS", 1),
        ("NOTES", 1),
        ("FIELDS", 2),
        ("LISTS", 1),
    ] {
        let line = report.lines().find(|l| l.starts_with(name));
        let numbers = line.unwrap_or_default().split(' ');
        let counts: Vec<u32> = numbers.filter_map(|word| word.parse().ok()).collect();
        assert!(
            counts.len() == kinds && counts.iter().all(|&frames| frames > 50),
            "{name}, start at {percent} %: {report}"
        );
    }
    report.into_owned()
}

#[test]
#[ignore = "opens a window and needs OpenGL"]
fn every_frame_shows_what_the_viewer_core_asked_for() {
    let folder = std::env::temp_dir().join(format!("blatt-pixel-test-{}", std::process::id()));
    std::fs::create_dir_all(&folder).unwrap();
    let pdf = folder.join("stripes.pdf");
    std::fs::write(&pdf, striped_pdf(60)).unwrap();
    // Starting large, some stand-ins end within the last row of pixels of a page.
    let book = "two-pages = true\ncover-page = true\n";
    for (percent, page, arrangement) in [(100, 1, ""), (220, 23, book)] {
        check(&folder, &pdf, percent, page, arrangement);
    }

    let pdf = folder.join("black.pdf");
    std::fs::write(&pdf, black_pdf(60)).unwrap();
    let report = check(&folder, &pdf, 100, 11, "two-pages = true\n");
    assert!(report.contains("EDGES light in 0 frames"), "{report}");
    std::fs::remove_dir_all(&folder).unwrap();
}
