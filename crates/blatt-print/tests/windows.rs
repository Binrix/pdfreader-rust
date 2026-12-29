//! Prints with Windows, but only into files and never on paper.
//!
//! ```text
//! cargo test --release -p blatt-print --test windows -- --ignored
//! ```
#![cfg(windows)]

use std::fs;
use std::path::PathBuf;

use blatt_print::{Copies, Error, Printed, Target, WindowsPrinter, print, sides};
use blatt_render::{CancelToken, PdfFile, Renderer};
use blatt_render_hayro::HayroRenderer;
use blatt_testkit::backend::{pixel, render, whole_page};
use blatt_testkit::{locked, pdf};

/// Comes with Windows and writes files. Every other printer might use paper.
const PRINTER: &str = "Microsoft Print to PDF";

/// Prints pages one after another into a new file, which stays for a look at it.
fn print_to_file(
    name: &str,
    document: &PdfFile,
    pages: &[u32],
    cancel: &CancelToken,
    progress: impl FnMut(usize),
) -> (Result<Printed, Error>, PathBuf) {
    let file = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(name);
    let _ = fs::remove_file(&file);
    let target = Target::named(PRINTER).unwrap();
    let printer = WindowsPrinter::start(&target, "A test of Blatt", Some(&file)).unwrap();
    let sides = sides(pages, Copies::ONE, target.prints_on_both_sides());
    let renderer = HayroRenderer::new();
    let result = print(&renderer, document, sides, printer, cancel, progress);
    (result, file)
}

#[test]
fn a_printer_that_is_not_there_is_an_error() {
    let error = Target::named("There is no printer of this name").unwrap_err();
    assert!(matches!(&error, Error::Printer(why) if !why.is_empty()));
}

#[test]
#[ignore = "needs the printer “Microsoft Print to PDF”"]
fn pages_of_all_sizes_and_rotations_come_out_upright() {
    // A red mark in the upper left corner of the page as it is shown, for each rotation.
    let page = |width: u32, height: u32, rotate: u32| {
        let (x, y) = match rotate {
            0 => (0, height - height / 4),
            90 => (0, 0),
            180 => (width - width / 4, 0),
            _ => (width - width / 4, height - height / 4),
        };
        let content = format!(
            "0.8 g 0 0 {width} {height} re f 1 0 0 rg {x} {y} {} {} re f",
            width / 4,
            height / 4
        );
        (
            format!("/MediaBox [0 0 {width} {height}] /Rotate {rotate}"),
            content,
        )
    };
    let pages = [
        page(595, 842, 0),
        page(842, 595, 0),
        page(595, 842, 90),
        page(595, 842, 180),
        page(842, 595, 270),
        page(300, 300, 0),
        page(2384, 3370, 0),
        page(595, 842, 270),
    ];
    // Width and height of each page as it is shown.
    let shown = [
        (595.0, 842.0),
        (842.0, 595.0),
        (842.0, 595.0),
        (595.0, 842.0),
        (595.0, 842.0),
        (300.0, 300.0),
        (2384.0, 3370.0),
        (842.0, 595.0),
    ];
    let data = PdfFile::new(pdf::document(pages));
    let all: Vec<u32> = (0..shown.len() as u32).collect();
    let (result, file) = print_to_file("mixed.pdf", &data, &all, &CancelToken::new(), |_| {});
    let printed = result.unwrap();
    assert_eq!((printed.sides, printed.failed), (all.len(), vec![]));

    let renderer = HayroRenderer::new();
    let doc = renderer
        .open(&PdfFile::new(fs::read(file).unwrap()))
        .unwrap();
    assert_eq!(renderer.page_count(&doc), all.len() as u32);
    for (page, (width, height)) in all.into_iter().zip(shown) {
        let paper = renderer.page_size(&doc, page).unwrap();
        assert_eq!(paper.width > paper.height, width > height, "page {page}");
        let mut request = whole_page(1.0);
        request.page = page;
        let sheet = render(&renderer, &doc, &request);
        // The page fills the sheet in one direction and is in the middle in the other.
        let scale = (paper.width / width).min(paper.height / height);
        let place = |x: f32, y: f32| {
            let x = paper.width / 2.0 + (x - 0.5) * width * scale;
            let y = paper.height / 2.0 + (y - 0.5) * height * scale;
            pixel(&sheet, x as u32, y as u32)
        };
        let near = |[r, g, b, _]: [u8; 4], to: [u8; 3]| {
            let is_near = |(a, b): (u8, u8)| a.abs_diff(b) < 12;
            [r, g, b].into_iter().zip(to).all(is_near)
        };
        let (red, gray) = ([255, 0, 0], [204; 3]);
        for (x, y, color) in [
            (0.03, 0.03, red),
            (0.22, 0.22, red),
            (0.28, 0.1, gray),
            (0.1, 0.28, gray),
            (0.97, 0.03, gray),
            (0.03, 0.97, gray),
            (0.97, 0.97, gray),
        ] {
            let found = place(x, y);
            assert!(near(found, color), "page {page} at {x}, {y}: {found:?}");
        }
    }
}

#[test]
#[ignore = "needs the printer “Microsoft Print to PDF”"]
fn a_locked_document_comes_out_without_a_password() {
    let (_, data) = locked::FILES[4];
    let document = PdfFile::new(data).with_password(locked::OWNER);
    let (result, file) = print_to_file(
        "locked.pdf",
        &document,
        &[0, 1],
        &CancelToken::new(),
        |_| {},
    );
    let printed = result.unwrap();
    assert_eq!((printed.sides, printed.failed), (2, vec![]));

    let renderer = HayroRenderer::new();
    let doc = renderer
        .open(&PdfFile::new(fs::read(file).unwrap()))
        .unwrap();
    assert_eq!(renderer.page_count(&doc), 2);
    // Its pages have a black box at the top.
    let sheet = render(&renderer, &doc, &whole_page(1.0));
    let [r, g, b, _] = pixel(&sheet, sheet.width / 2, sheet.height / 8);
    assert!(r < 12 && g < 12 && b < 12, "{r} {g} {b}");
}

#[test]
#[ignore = "needs the printer “Microsoft Print to PDF”"]
fn a_cancelled_job_leaves_no_document() {
    let pages = (0..30).map(|_| ("/MediaBox [0 0 595 842]", "0 g 9 9 99 99 re f"));
    let data = PdfFile::new(pdf::document(pages));
    let cancel = CancelToken::new();
    let pages: Vec<u32> = (0..30).collect();
    let mut last = 0;
    let (result, file) = print_to_file("cancelled.pdf", &data, &pages, &cancel, |done| {
        last = done;
        if done == 3 {
            cancel.cancel();
        }
    });
    assert!(matches!(result, Err(Error::Cancelled)));
    assert_eq!(last, 3);
    let left = fs::read(file).unwrap_or_default();
    assert!(!left.starts_with(b"%PDF"), "{} bytes", left.len());
}
