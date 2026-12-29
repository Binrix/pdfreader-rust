//! Prints small documents on paper that exists only in memory.

use std::cell::RefCell;
use std::fmt;
use std::rc::Rc;
use std::sync::atomic::{AtomicUsize, Ordering};

use blatt_print::{Area, Copies, Error, Paper, Picture, Printed, Printer, print, sides};
use blatt_render::{CancelToken, PdfFile, Renderer, Size, Tile, TileRequest};
use blatt_render_hayro::{HayroDoc, HayroRenderer};
use blatt_testkit::backend::BLACK_CORNER;
use blatt_testkit::{locked, pdf};

const WHITE: [u8; 3] = [255; 3];
const BLACK: [u8; 3] = [0; 3];

/// A sheet with everything that has been drawn on the part that can be printed on.
struct Sheet {
    paper: Paper,
    /// Blue, green and red of each dot.
    dots: Vec<[u8; 3]>,
    is_ended: bool,
}

impl Sheet {
    /// Returns the color at `x`, `y` in shares of the part that can be printed on.
    fn at(&self, x: f64, y: f64) -> [u8; 3] {
        let (width, height) = self.paper.printable;
        let dot =
            |share: f64, size: u32| ((share * f64::from(size)) as usize).min(size as usize - 1);
        self.dots[dot(y, height) * width as usize + dot(x, width)]
    }

    /// Returns the first and the last column and row that are not white.
    fn ink(&self) -> Option<(u32, u32, u32, u32)> {
        let width = self.paper.printable.0 as usize;
        let ink = |(_, dot): &(usize, &[u8; 3])| **dot != WHITE;
        let places = || {
            let inked = self.dots.iter().enumerate().filter(ink);
            inked.map(|(i, _)| ((i % width) as u32, (i / width) as u32))
        };
        Some((
            places().map(|p| p.0).min()?,
            places().map(|p| p.0).max()?,
            places().map(|p| p.1).min()?,
            places().map(|p| p.1).max()?,
        ))
    }
}

#[derive(Default)]
struct Tray {
    sheets: Vec<Sheet>,
    is_finished: bool,
}

/// Where a printer is to fail.
#[derive(Clone, Copy, PartialEq)]
enum Fault {
    Begin(usize),
    Draw,
    End,
    Finish,
}

struct TestPrinter {
    /// Paper with its long side up.
    paper: Paper,
    can_turn: bool,
    fault: Option<Fault>,
    tray: Rc<RefCell<Tray>>,
}

impl TestPrinter {
    /// A4 at 100 dpi with margins of 20 dots, 40 below.
    fn new() -> (Self, Rc<RefCell<Tray>>) {
        let paper = Paper {
            size: (827, 1169),
            margin: (20, 20),
            printable: (787, 1109),
            dpi: (100, 100),
        };
        let tray = Rc::new(RefCell::new(Tray::default()));
        let printer = Self {
            paper,
            can_turn: true,
            fault: None,
            tray: Rc::clone(&tray),
        };
        (printer, tray)
    }

    fn fail(&self, fault: Fault) -> Result<(), Error> {
        if self.fault == Some(fault) {
            Err(Error::Printer("out of paper".into()))
        } else {
            Ok(())
        }
    }
}

impl Printer for TestPrinter {
    fn begin_page(&mut self, is_wide: bool) -> Result<Paper, Error> {
        self.fail(Fault::Begin(self.tray.borrow().sheets.len()))?;
        let swap = |(a, b)| (b, a);
        let paper = if is_wide && self.can_turn {
            Paper {
                size: swap(self.paper.size),
                margin: swap(self.paper.margin),
                printable: swap(self.paper.printable),
                dpi: swap(self.paper.dpi),
            }
        } else {
            self.paper
        };
        let dots = paper.printable.0 as usize * paper.printable.1 as usize;
        self.tray.borrow_mut().sheets.push(Sheet {
            paper,
            dots: vec![WHITE; dots],
            is_ended: false,
        });
        Ok(paper)
    }

    fn draw(&mut self, picture: &Picture<'_>, area: Area) -> Result<(), Error> {
        self.fail(Fault::Draw)?;
        let mut tray = self.tray.borrow_mut();
        let sheet = tray.sheets.last_mut().expect("no page has begun");
        assert!(!sheet.is_ended);
        let bytes = if picture.is_gray { 1 } else { 3 };
        let row_bytes = (picture.width as usize * bytes).next_multiple_of(4);
        assert_eq!(picture.bytes.len(), row_bytes * picture.height as usize);
        let (width, height) = sheet.paper.printable;
        assert!(area.x + area.width <= width && area.y + area.height <= height);
        for y in 0..area.height {
            let row = (y * picture.height / area.height) as usize * row_bytes;
            for x in 0..area.width {
                let at = row + (x * picture.width / area.width) as usize * bytes;
                let dot = if picture.is_gray {
                    [picture.bytes[at]; 3]
                } else {
                    picture.bytes[at..at + 3].try_into().unwrap()
                };
                sheet.dots[((area.y + y) * width + area.x + x) as usize] = dot;
            }
        }
        Ok(())
    }

    fn end_page(&mut self) -> Result<(), Error> {
        self.fail(Fault::End)?;
        let mut tray = self.tray.borrow_mut();
        tray.sheets.last_mut().expect("no page has begun").is_ended = true;
        Ok(())
    }

    fn finish(self) -> Result<(), Error> {
        self.fail(Fault::Finish)?;
        self.tray.borrow_mut().is_finished = true;
        Ok(())
    }
}

/// Prints one side after another and returns the result with what is in the tray.
fn print_with<R: Renderer>(
    renderer: &R,
    file: &PdfFile,
    pages: &[u32],
    change: impl FnOnce(&mut TestPrinter),
) -> (Result<Printed, Error>, Tray) {
    let (mut printer, tray) = TestPrinter::new();
    change(&mut printer);
    let result = print(
        renderer,
        file,
        sides(pages, Copies::ONE, false),
        printer,
        &CancelToken::new(),
        |_| {},
    );
    (result, tray.take())
}

fn print_all(file: &PdfFile, change: impl FnOnce(&mut TestPrinter)) -> Tray {
    let renderer = HayroRenderer::new();
    let count = renderer.page_count(&renderer.open(file).unwrap());
    let pages: Vec<u32> = (0..count).collect();
    let (result, tray) = print_with(&renderer, file, &pages, change);
    let printed = result.unwrap();
    assert_eq!((printed.sides, printed.failed), (pages.len(), vec![]));
    assert!(tray.is_finished && tray.sheets.iter().all(|sheet| sheet.is_ended));
    assert_eq!(tray.sheets.len(), pages.len());
    tray
}

/// Pages with a black mark in their upper left corner, as large as a quarter of A4.
fn marked(pages: &[&str]) -> PdfFile {
    let pages = pages.iter().map(|entries| (entries, BLACK_CORNER));
    PdfFile::new(pdf::document(pages))
}

/// Tells which corners of a page are black: upper left, upper right, lower left, lower right.
fn corners(sheet: &Sheet) -> [bool; 4] {
    let (left, right, top, bottom) = sheet.ink().expect("the page is empty");
    let (width, height) = sheet.paper.printable;
    let middle = (width / 2, height / 2);
    [
        left < middle.0 && top < middle.1,
        right > middle.0 + 2 && top < middle.1,
        left < middle.0 && bottom > middle.1 + 2,
        right > middle.0 + 2 && bottom > middle.1 + 2,
    ]
}

#[test]
fn pages_of_all_sizes_and_rotations_stand_upright() {
    let file = marked(&[
        "/MediaBox [0 0 595 842]",
        "/MediaBox [0 0 595 842] /Rotate 90",
        "/MediaBox [0 0 595 842] /Rotate 180",
        "/MediaBox [0 0 595 842] /Rotate 270",
        // The same as the first page, but only its upper half.
        "/MediaBox [0 0 595 842] /CropBox [0 421 595 842]",
    ]);
    let tray = print_all(&file, |_| {});
    let is_wide = |sheet: &Sheet| sheet.paper.size.0 > sheet.paper.size.1;
    let wide: Vec<bool> = tray.sheets.iter().map(is_wide).collect();
    assert_eq!(wide, [false, true, false, true, true]);
    let black = [
        [true, false, false, false],
        // Turned to the right, the upper left corner is on the upper right.
        [false, true, false, false],
        [false, false, false, true],
        [false, false, true, false],
    ];
    for (sheet, black) in tray.sheets.iter().zip(black) {
        assert_eq!(corners(sheet), black);
    }
    let half = &tray.sheets[4];
    assert_eq!((half.at(0.4, 0.5), half.at(0.6, 0.5)), (BLACK, WHITE));
}

#[test]
fn a_wide_page_is_turned_on_paper_that_cannot_be() {
    let file = marked(&["/MediaBox [0 0 595 842]", "/MediaBox [0 0 842 595]"]);
    let tray = print_all(&file, |printer| printer.can_turn = false);
    assert!(tray.sheets.iter().all(|s| s.paper.size == (827, 1169)));
    assert_eq!(corners(&tray.sheets[0]), [true, false, false, false]);
    // Turned to the left, the top is on the left and what was on the left is below.
    let sheet = &tray.sheets[1];
    let (left, right, top, bottom) = sheet.ink().unwrap();
    // 297.5 by 174 points of 842 by 595, at the same scale as a page of A4.
    let scale = f64::from(sheet.paper.printable.1) / 842.0;
    let near = |dots: u32, points: f64| (f64::from(dots) - points * scale).abs() < 2.5;
    assert!(near(right - left + 1, 174.0), "{left}..{right}");
    assert!(near(bottom - top + 1, 297.5), "{top}..{bottom}");
    assert!(sheet.paper.printable.1 - bottom <= 2, "{bottom}");
}

#[test]
fn small_and_large_pages_fill_the_paper() {
    let black = "0 g -999 -999 99999 99999 re f";
    let sizes = ["200 283", "595 842", "2384 3370", "1000 1000", "14400 90"];
    let pages = sizes.map(|size| (format!("/MediaBox [0 0 {size}]"), black));
    let tray = print_all(&PdfFile::new(pdf::document(pages)), |_| {});
    for (sheet, size) in tray.sheets.iter().zip(sizes) {
        let (left, right, top, bottom) = sheet.ink().unwrap();
        let (width, height) = sheet.paper.printable;
        let full = right - left + 1 >= width - 1 || bottom - top + 1 >= height - 1;
        assert!(full, "{size}: {:?}", (left, right, top, bottom));
        let (across, down) = size.split_once(' ').unwrap();
        let shape = across.parse::<f64>().unwrap() / down.parse::<f64>().unwrap();
        let printed = f64::from(right - left + 1) / f64::from(bottom - top + 1);
        assert!((printed / shape - 1.0).abs() < 0.1, "{size}: {printed}");
    }
}

#[test]
fn tiles_put_together_equal_the_page_in_one() {
    // At 600 dpi, the page consists of twelve tiles.
    let text = "BT /F 60 Tf 40 700 Td (Tiles) Tj 0 -300 Td (of a page) Tj ET \
                0.8 0.1 0.1 rg 60 80 400 200 re f";
    let file = PdfFile::new(pdf::a4("", text));
    let fine = |printer: &mut TestPrinter| {
        printer.paper = Paper {
            size: (4960, 7016),
            margin: (0, 0),
            printable: (4960, 7016),
            dpi: (600, 600),
        };
    };
    let tray = print_all(&file, fine);
    let sheet = &tray.sheets[0];

    let renderer = HayroRenderer::new();
    let doc = renderer.open(&file).unwrap();
    let request = TileRequest {
        page: 0,
        scale: (4960.0_f64 / 595.0).min(7016.0 / 842.0) as f32,
        edge: 8192,
        col: 0,
        row: 0,
        priority: blatt_render::Priority::Neighbor,
    };
    let whole = renderer.render_tile(&doc, &request, &CancelToken::new());
    let whole: Tile = whole.unwrap().unwrap();
    let left = (4960 - whole.width) / 2;
    let (pixels, _) = whole.rgba.as_chunks::<4>();
    for (i, [r, g, b, _]) in pixels.iter().enumerate() {
        let (x, y) = (i as u32 % whole.width, i as u32 / whole.width);
        let dot = sheet.dots[(y * 4960 + left + x) as usize];
        // The rasterizer may round differently from one tile to another.
        let near = |a: u8, b: u8| a.abs_diff(b) <= 2;
        assert!(
            near(dot[0], *b) && near(dot[1], *g) && near(dot[2], *r),
            "({x}, {y})"
        );
    }
}

#[test]
fn copies_keep_their_order_and_empty_sides_stay_empty() {
    let shades = [0.0, 0.3, 0.6];
    let pages = shades.map(|gray| {
        (
            "/MediaBox [0 0 595 842]",
            format!("{gray} g 0 0 595 842 re f"),
        )
    });
    let file = PdfFile::new(pdf::document(pages));
    let (printer, tray) = TestPrinter::new();
    let copies = Copies {
        count: 2,
        is_collated: true,
    };
    let mut progress = Vec::new();
    let printed = print(
        &HayroRenderer::new(),
        &file,
        sides(&[0, 1, 2], copies, true),
        printer,
        &CancelToken::new(),
        |done| progress.push(done),
    );
    assert_eq!(printed.unwrap().sides, 6);
    // Before each of the seven sides, one of them empty, and before the document is closed.
    assert_eq!(progress, [0, 1, 2, 3, 4, 5, 6, 7]);
    let tray = tray.take();
    let shades: Vec<u8> = tray.sheets.iter().map(|s| s.at(0.5, 0.5)[0]).collect();
    assert_eq!(shades[..3], shades[4..]);
    assert!(shades[0] < shades[1] && shades[1] < shades[2] && shades[2] < 255);
    assert!(tray.sheets[3].ink().is_none());
}

#[test]
fn cancelling_gives_up_the_document() {
    let file = marked(&["/MediaBox [0 0 595 842]"; 5]);
    let renderer = HayroRenderer::new();
    for stop_at in [0, 3] {
        let (printer, tray) = TestPrinter::new();
        let cancel = CancelToken::new();
        let pages = sides(&[0, 1, 2, 3, 4], Copies::ONE, false);
        let result = print(&renderer, &file, pages, printer, &cancel, |done| {
            if done == stop_at {
                cancel.cancel();
            }
        });
        assert_eq!(result, Err(Error::Cancelled));
        let tray = tray.take();
        assert!(!tray.is_finished);
        assert_eq!(tray.sheets.len(), stop_at);
    }
}

#[test]
fn a_printer_that_fails_ends_the_document() {
    let file = marked(&["/MediaBox [0 0 595 842]"; 3]);
    let renderer = HayroRenderer::new();
    let faults = [
        (Fault::Begin(0), 0),
        (Fault::Begin(2), 2),
        (Fault::Draw, 1),
        (Fault::End, 1),
        (Fault::Finish, 3),
    ];
    for (fault, sheets) in faults {
        let change = |printer: &mut TestPrinter| printer.fault = Some(fault);
        let (result, tray) = print_with(&renderer, &file, &[0, 1, 2], change);
        assert_eq!(result, Err(Error::Printer("out of paper".into())));
        assert!(!tray.is_finished);
        assert_eq!(tray.sheets.len(), sheets);
    }
    let no_paper = |printer: &mut TestPrinter| printer.paper.printable = (0, 0);
    let (result, _) = print_with(&renderer, &file, &[0], no_paper);
    assert_eq!(result, Err(Error::NoPaper));
}

/// Draws all pages but some. Each of these leaves the document useless, as a panic does.
struct Fragile {
    inner: HayroRenderer,
    broken: &'static [u32],
    opened: AtomicUsize,
}

struct FragileDoc {
    inner: HayroDoc,
    is_broken: AtomicUsize,
}

#[derive(Debug)]
struct Broken;

impl fmt::Display for Broken {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("broken")
    }
}

impl std::error::Error for Broken {}

impl Renderer for Fragile {
    type Doc = FragileDoc;
    type Error = Broken;

    fn open(&self, file: &PdfFile) -> Result<FragileDoc, Broken> {
        self.opened.fetch_add(1, Ordering::Relaxed);
        Ok(FragileDoc {
            inner: self.inner.open(file).map_err(|_| Broken)?,
            is_broken: AtomicUsize::new(0),
        })
    }

    fn page_count(&self, doc: &FragileDoc) -> u32 {
        self.inner.page_count(&doc.inner)
    }

    fn page_size(&self, doc: &FragileDoc, page: u32) -> Result<Size, Broken> {
        self.inner.page_size(&doc.inner, page).map_err(|_| Broken)
    }

    fn render_tile(
        &self,
        doc: &FragileDoc,
        req: &TileRequest,
        cancel: &CancelToken,
    ) -> Result<Option<Tile>, Broken> {
        if self.broken.contains(&req.page) {
            doc.is_broken.store(1, Ordering::Relaxed);
        }
        if doc.is_broken.load(Ordering::Relaxed) > 0 {
            return Err(Broken);
        }
        let tile = self.inner.render_tile(&doc.inner, req, cancel);
        tile.map_err(|_| Broken)
    }
}

fn fragile(broken: &'static [u32]) -> Fragile {
    Fragile {
        inner: HayroRenderer::new(),
        broken,
        opened: AtomicUsize::new(0),
    }
}

#[test]
fn a_page_that_cannot_be_drawn_stays_empty_and_is_reported_once() {
    let file = marked(&["/MediaBox [0 0 595 842]"; 4]);
    let renderer = fragile(&[1]);
    let (result, tray) = print_with(&renderer, &file, &[0, 1, 2, 1, 3], |_| {});
    let printed = result.unwrap();
    assert_eq!((printed.sides, printed.failed), (5, vec![1]));
    let empty: Vec<bool> = tray.sheets.iter().map(|s| s.ink().is_none()).collect();
    assert_eq!(empty, [false, true, false, true, false]);
    assert!(tray.is_finished);
    assert_eq!(
        renderer.opened.into_inner(),
        3,
        "once more after each of them"
    );
}

#[test]
fn a_locked_document_is_printed_with_its_password() {
    for (name, data) in locked::FILES {
        let file = PdfFile::new(data);
        // The first page takes its document down, which then has to be opened once more.
        let renderer = fragile(&[0]);
        let opened = file.with_password(locked::USER);
        let (result, tray) = print_with(&renderer, &opened, &[0, 1], |_| {});
        assert_eq!(result.unwrap().failed, [0], "{name}");
        assert_eq!(renderer.opened.into_inner(), 2);
        // Its pages have a black box at the top.
        assert!(tray.sheets[1].at(0.5, 0.12)[0] < 10, "{name}");

        for wrong in [file.clone(), file.with_password("Schluessel")] {
            let (result, tray) = print_with(&HayroRenderer::new(), &wrong, &[0, 1], |_| {});
            assert!(matches!(result, Err(Error::Unreadable(_))), "{name}");
            assert!(tray.sheets.is_empty() && !tray.is_finished);
        }
    }
}

#[test]
fn a_page_that_does_not_exist_is_reported() {
    let file = marked(&["/MediaBox [0 0 595 842]"]);
    let (result, tray) = print_with(&HayroRenderer::new(), &file, &[0, 7], |_| {});
    assert_eq!(result.unwrap().failed, [7]);
    assert_eq!(tray.sheets.len(), 2);
}

#[test]
fn nothing_is_printed_if_no_page_can_be_drawn() {
    let file = marked(&["/MediaBox [0 0 595 842]"; 2]);
    let (result, tray) = print_with(&fragile(&[0, 1]), &file, &[0, 1], |_| {});
    assert_eq!(result, Err(Error::NothingDrawn));
    assert!(!tray.is_finished);
    let (result, tray) = print_with(&HayroRenderer::new(), &file, &[], |_| {});
    assert_eq!(result, Err(Error::NothingDrawn));
    assert!(!tray.is_finished && tray.sheets.is_empty());
}

#[test]
fn a_document_that_cannot_be_opened_is_reported() {
    let garbage = PdfFile::new(*b"not a pdf");
    let (result, tray) = print_with(&HayroRenderer::new(), &garbage, &[0], |_| {});
    assert!(matches!(result, Err(Error::Unreadable(_))));
    assert!(tray.sheets.is_empty());
}
