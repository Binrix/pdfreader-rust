//! Printing a document, away from the UI thread.
//!
//! One thread per job shows the dialog of the system, renders the pages and hands them to the
//! printer. It opens the document once more from the same file: pages on paper and pages on
//! screen do not wait for each other, and printing goes on when the user opens another file.

use std::fmt;
use std::io;
use std::sync::Arc;
use std::thread;

use blatt_pdf::EditError;
use blatt_print::{Copies, Error, Offer, Printer, Selection, WindowsPrinter, sides};
use blatt_render::{CancelToken, PdfFile};
use blatt_render_hayro::HayroRenderer;

use crate::document::{Message, Outbox};
use crate::edits::Snapshot;
use crate::text::Source;

/// Raster threads for a page. Most of the time goes to the print system, which has one thread,
/// so more of them would only take the processor away from the window.
const RASTER_THREADS: u16 = 2;

/// What the user wants to print.
struct Original {
    /// Name of the file, which the queue of the printer shows.
    name: String,
    file: PdfFile,
    /// What there is to choose from in the dialog.
    offer: Offer,
}

/// How far a job has come.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum News {
    /// The user has answered the dialog, and the printer is being asked.
    Chosen,
    /// This many of all sides are done. Once all of them are, the print system closes the
    /// document, which can no longer be given up.
    Printing {
        done: usize,
        sides: usize,
    },
    Ended(Result<Sent, PrintError>),
}

/// Why nothing has been printed, worded for the user.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PrintError {
    /// The document does not allow it.
    Forbidden,
    /// The changes to the document cannot be written.
    Edit(EditError),
    Failed(Error),
}

impl fmt::Display for PrintError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Forbidden => f.write_str("The author of this document does not allow printing"),
            Self::Edit(e) => write!(f, "The changes cannot be printed: {e}"),
            Self::Failed(e) => e.fmt(f),
        }
    }
}

impl std::error::Error for PrintError {}

impl From<Error> for PrintError {
    fn from(e: Error) -> Self {
        Self::Failed(e)
    }
}

/// What has gone to the printer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Sent {
    /// Name of the printer.
    pub printer: String,
    /// Sides with a page on them.
    pub sides: usize,
    /// Pages that could not be drawn, counted from 0.
    pub failed: Vec<u32>,
}

/// What to print and how often, from the answer to the dialog.
struct Order {
    printer: String,
    selection: Selection,
    copies: Copies,
    on_both_sides: bool,
}

/// Asks the user for printer and pages, and prints them, if `source` allows it.
///
/// What is printed is the `document` as the window shows it, whether it has been saved or not.
/// `name` is that of its file, and `offer` what there is to choose from. The dialog belongs to `window`, which takes no input as long as it is open. Everything that
/// happens comes as [`Message::Printing`], at last [`News::Ended`]. Setting the token that this
/// returns gives the document up, but does not close the dialog.
///
/// # Errors
///
/// Fails if `window` is no window of the system or if there is no thread to be had.
pub fn start(
    window: &slint::Window,
    source: Arc<Source>,
    document: Snapshot,
    name: String,
    offer: Offer,
    outbox: Outbox,
) -> io::Result<CancelToken> {
    let owner = blatt_print::Owner::new(&window.window_handle())?;
    let cancel = CancelToken::new();
    let token = cancel.clone();
    let send = move |news| {
        // Without a window there is nobody left to tell.
        outbox.send(Message::Printing(news));
    };
    thread::Builder::new().name("print".into()).spawn(move || {
        let print = || {
            let file = document.file().map_err(PrintError::Edit)?;
            let original = Original { name, file, offer };
            let choice = blatt_print::choose(owner, original.offer)?.ok_or(Error::Cancelled)?;
            let order = Order {
                printer: choice.target.name(),
                selection: choice.selection,
                copies: choice.copies,
                on_both_sides: choice.target.prints_on_both_sides(),
            };
            let open = || WindowsPrinter::start(&choice.target, &original.name, None);
            Ok(carry_out(&original, order, open, &token, &send)?)
        };
        send(News::Ended(if_allowed(source, print)));
    })?;
    Ok(cancel)
}

/// Runs `print`, which begins with the dialog, unless the document forbids printing.
fn if_allowed(
    source: Arc<Source>,
    print: impl FnOnce() -> Result<Sent, PrintError>,
) -> Result<Sent, PrintError> {
    if !source.permissions().print {
        return Err(PrintError::Forbidden);
    }
    // The user may open another document long before this one is printed.
    drop(source);
    print()
}

/// Prints what the user has chosen; `open` begins the document on the printer.
fn carry_out<P: Printer>(
    original: &Original,
    order: Order,
    open: impl FnOnce() -> Result<P, Error>,
    cancel: &CancelToken,
    send: &impl Fn(News),
) -> Result<Sent, Error> {
    send(News::Chosen);
    let pages = order.selection.pages(original.offer.pages);
    let list = sides(&pages, order.copies, order.on_both_sides);
    let count = list.len();
    let renderer = HayroRenderer::with_raster_threads(RASTER_THREADS);
    // Can wait for the user, for example to name a file.
    let printer = open()?;
    let progress = |done| send(News::Printing { done, sides: count });
    let printed = blatt_print::print(&renderer, &original.file, list, printer, cancel, progress)?;
    Ok(Sent {
        printer: order.printer,
        sides: printed.sides,
        failed: printed.failed,
    })
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::ops::Range;
    use std::sync::{Arc, Mutex};

    use blatt_doc::{AddAnnotations, FillField, NewAnnotation};
    use blatt_pdf::{Annotation, FieldValue, Markup, MarkupKind, Note, Quad};
    use blatt_print::{Area, Paper, Picture};
    use blatt_testkit::{form, locked, pdf};

    use super::*;
    use crate::document::tests::TempFile;
    use crate::edits::tests::Desk;
    use crate::page_map::tests::{delete, move_to};
    use crate::page_texts::tests::{locked_sources, protected_source, source};

    /// A printer without paper that can be cancelled or fail at a page.
    #[derive(Default)]
    struct TestPrinter {
        pages: usize,
        /// Which of the pages are wider than high, and which should be.
        wide: Vec<bool>,
        expects_wide: Option<Vec<bool>>,
        cancels_at: Option<(usize, CancelToken)>,
        fails_at: Option<usize>,
        /// How much yellow there is on each page, in pixels.
        yellow: Arc<Mutex<Vec<usize>>>,
    }

    impl Printer for TestPrinter {
        fn begin_page(&mut self, is_wide: bool) -> Result<Paper, Error> {
            self.pages += 1;
            self.yellow.lock().unwrap().push(0);
            self.wide.push(is_wide);
            if let Some((page, cancel)) = &self.cancels_at
                && *page == self.pages
            {
                cancel.cancel();
            }
            if self.fails_at == Some(self.pages) {
                return Err(Error::Printer("out of paper".into()));
            }
            Ok(Paper {
                size: (120, 170),
                margin: (5, 5),
                printable: (110, 160),
                dpi: (14, 14),
            })
        }

        fn draw(&mut self, picture: &Picture<'_>, _area: Area) -> Result<(), Error> {
            if !picture.is_gray {
                let rows = picture
                    .bytes
                    .chunks(picture.bytes.len() / picture.height as usize);
                let pixels = rows.flat_map(|row| row.as_chunks::<3>().0);
                let is_yellow = |&&[b, g, r]: &&[u8; 3]| b < 100 && g > 200 && r > 200;
                let count = pixels.filter(is_yellow).count();
                *self.yellow.lock().unwrap().last_mut().unwrap() += count;
            }
            Ok(())
        }

        fn end_page(&mut self) -> Result<(), Error> {
            Ok(())
        }

        fn finish(self) -> Result<(), Error> {
            if let Some(expected) = self.expects_wide {
                assert_eq!(self.wide, expected);
            }
            Ok(())
        }
    }

    fn original(pages: u32) -> Original {
        let page = ("/MediaBox [0 0 595 842]", "0 g 99 99 99 99 re f");
        Original {
            name: "Test.pdf".into(),
            file: PdfFile::new(pdf::document((0..pages).map(|_| page))),
            offer: Offer {
                pages,
                current: 1,
                begins_with_current: false,
            },
        }
    }

    /// Prints three pages twice and returns the result with everything that was told.
    fn print_twice(
        printer: Result<TestPrinter, Error>,
        cancel: &CancelToken,
    ) -> (Result<Sent, Error>, Vec<News>) {
        let order = Order {
            printer: "Test".into(),
            selection: Selection::Ranges(vec![(1, 3)]),
            copies: Copies {
                count: 2,
                is_collated: true,
            },
            on_both_sides: false,
        };
        let news = RefCell::new(Vec::new());
        let send = |new| news.borrow_mut().push(new);
        let result = carry_out(&original(5), order, || printer, cancel, &send);
        (result, news.into_inner())
    }

    fn printing(sides: Range<usize>) -> Vec<News> {
        let of_6 = sides.map(|done| News::Printing { done, sides: 6 });
        [News::Chosen].into_iter().chain(of_6).collect()
    }

    #[test]
    fn a_ban_on_printing_comes_before_the_dialog() {
        for permissions in [-4 - 4, -4 - 4 - 16] {
            let source = protected_source(permissions, &["one"]);
            let result = if_allowed(source, || panic!("the dialog would be open"));
            assert_eq!(result, Err(PrintError::Forbidden));
        }
        // The last one forbids copying, and printing in full quality.
        for source in [
            source(&["one"]),
            protected_source(-4, &["one"]),
            protected_source(-4 - 16 - 2048, &["one"]),
        ] {
            let result = if_allowed(source, || Err(Error::Cancelled.into()));
            assert_eq!(result, Err(PrintError::Failed(Error::Cancelled)));
        }
    }

    #[test]
    fn only_the_owner_of_a_locked_document_may_print_it() {
        for source in locked_sources(locked::USER) {
            let result = if_allowed(source, || panic!("the dialog would be open"));
            assert_eq!(result, Err(PrintError::Forbidden));
        }
        for source in locked_sources(locked::OWNER) {
            let original = Original {
                file: source.file().clone(),
                ..original(2)
            };
            let order = Order {
                printer: "Test".into(),
                selection: Selection::All,
                copies: Copies::ONE,
                on_both_sides: false,
            };
            let result = if_allowed(source, || {
                let open = || Ok(TestPrinter::default());
                Ok(carry_out(
                    &original,
                    order,
                    open,
                    &CancelToken::new(),
                    &|_| {},
                )?)
            });
            let sent = result.unwrap();
            assert_eq!((sent.sides, sent.failed), (2, vec![]));
        }
    }

    #[test]
    fn what_is_in_the_window_is_printed() {
        let page = ("/MediaBox [0 0 595 842]", "0 g 99 99 99 99 re f");
        let file = TempFile::new("print.pdf", &pdf::document([page; 4]));
        let mut desk = Desk::new(&file, "").unwrap();
        // Not saved, and not even worked out for the window yet.
        desk.turn(3);
        desk.edit(delete(&[0]));
        desk.edit(move_to(&[2], 0));
        // A third of the width and a fifth of the height of the second page of the file.
        let areas = [Quad::upright(300.0, 500.0, 500.0, 668.0)];
        let marking = Markup::new(MarkupKind::Highlight, areas, [255, 230, 51]);
        let marking = Annotation::Markup(marking);
        desk.edit(Box::new(AddAnnotations::new([NewAnnotation {
            page: 1,
            annotation: marking,
        }])));
        let original = Original {
            file: desk.snapshot().file().unwrap(),
            ..original(3)
        };
        let order = Order {
            printer: "Test".into(),
            selection: Selection::All,
            copies: Copies::ONE,
            on_both_sides: false,
        };
        let printer = TestPrinter {
            expects_wide: Some(vec![true, false, false]),
            ..Default::default()
        };
        let yellow = Arc::clone(&printer.yellow);
        let sent = carry_out(
            &original,
            order,
            || Ok(printer),
            &CancelToken::new(),
            &|_| {},
        );
        assert_eq!(sent.unwrap().sides, 3);
        // The paper has 110 by 160 pixels, and the page almost fills it.
        let yellow = yellow.lock().unwrap();
        assert!(matches!(yellow[..], [0, 1000..1400, 0]), "{yellow:?}");
    }

    #[test]
    fn notes_are_printed_with_and_without_a_picture_of_their_own() {
        let bare = "/Annots [<< /Subtype /Text /Rect [20 40 40 60] /C [1 0.9 0.2] >>]";
        // Small pages, on which a note is large.
        let pages = [bare, ""].map(|notes| (format!("/MediaBox [0 0 59.5 84.2] {notes}"), ""));
        let file = TempFile::new("print-notes.pdf", &pdf::document(pages));
        let mut desk = Desk::new(&file, "").unwrap();
        desk.edit(Box::new(AddAnnotations::new([NewAnnotation {
            page: 1,
            annotation: Annotation::Note(Note::new([20.0, 24.2], [255, 230, 51], "Text")),
        }])));
        let original = Original {
            file: desk.snapshot().file().unwrap(),
            ..original(2)
        };
        let order = Order {
            printer: "Test".into(),
            selection: Selection::All,
            copies: Copies::ONE,
            on_both_sides: false,
        };
        let printer = TestPrinter::default();
        let yellow = Arc::clone(&printer.yellow);
        let token = CancelToken::new();
        let sent = carry_out(&original, order, || Ok(printer), &token, &|_| {});
        assert_eq!(sent.unwrap().sides, 2);
        let yellow = yellow.lock().unwrap();
        // The sheets have the same size and the same place.
        assert!(matches!(yellow[..], [500..1300, 500..1300]), "{yellow:?}");
        assert_eq!(yellow[0], yellow[1]);
    }

    #[test]
    fn fields_are_printed_as_they_are_filled_in() {
        let entries = format!("{} /Fields [@0 @1 @2]", form::FONTS);
        let yellow = "/DA (/Helv 20 Tf 1 0.9 0.2 rg)";
        let objects = [
            format!(
                "<< /Subtype /Widget /F 4 /Rect [5 50 55 75] /FT /Tx /T (a) {yellow} /V (HHH) >>"
            ),
            format!("<< /Subtype /Widget /F 4 /Rect [5 20 55 45] /FT /Tx /T (b) {yellow} >>"),
            format!("<< /Subtype /Widget /F 4 /Rect [5 50 55 75] /FT /Tx /T (c) {yellow} >>"),
        ];
        // The first field has no picture, and the second one is empty. So is the one on the second
        // page, of which nothing but its place in the window is to be seen.
        let page = "/MediaBox [0 0 59.5 84.2]";
        let data = form::file(&entries, &[(page, &[0, 1]), (page, &[2])], &objects);
        let file = TempFile::new("print-form.pdf", &data);
        let mut desk = Desk::new(&file, "").unwrap();
        let count = |desk: &Desk| {
            let original = Original {
                file: desk.snapshot().file().unwrap(),
                ..original(2)
            };
            let order = Order {
                printer: "Test".into(),
                selection: Selection::All,
                copies: Copies::ONE,
                on_both_sides: false,
            };
            let printer = TestPrinter::default();
            let yellow = Arc::clone(&printer.yellow);
            let token = CancelToken::new();
            let sent = carry_out(&original, order, || Ok(printer), &token, &|_| {});
            assert_eq!(sent.unwrap().sides, 2);
            yellow.lock().unwrap().clone()
        };
        // The window does that as soon as it knows the form.
        desk.after_edit();
        let before = count(&desk);
        assert!(before[0] > 100 && before[1] == 0, "{before:?}");
        desk.edit(Box::new(FillField::new(1, 0, FieldValue::text("HHH"))));
        let after = count(&desk);
        assert!(
            after[0].abs_diff(2 * before[0]) < 20 && after[1] == 0,
            "{before:?}, {after:?}"
        );
    }

    #[test]
    fn every_side_is_announced() {
        let (result, news) = print_twice(Ok(TestPrinter::default()), &CancelToken::new());
        let sent = Sent {
            printer: "Test".into(),
            sides: 6,
            failed: vec![],
        };
        assert_eq!(result, Ok(sent));
        assert_eq!(news, printing(0..7));
    }

    #[test]
    fn a_job_can_be_given_up() {
        let cancel = CancelToken::new();
        let printer = TestPrinter {
            cancels_at: Some((3, cancel.clone())),
            ..Default::default()
        };
        let (result, news) = print_twice(Ok(printer), &cancel);
        assert_eq!(result, Err(Error::Cancelled));
        assert_eq!(news, printing(0..3));
    }

    #[test]
    fn a_printer_that_fails_ends_the_job() {
        let printer = TestPrinter {
            fails_at: Some(2),
            ..Default::default()
        };
        let (result, news) = print_twice(Ok(printer), &CancelToken::new());
        assert_eq!(result, Err(Error::Printer("out of paper".into())));
        assert_eq!(news, printing(0..2));
        // Not even the document is opened if the printer is gone or the user names no file.
        let (result, news) = print_twice(Err(Error::Cancelled), &CancelToken::new());
        assert_eq!((result, news), (Err(Error::Cancelled), printing(0..0)));
    }
}
