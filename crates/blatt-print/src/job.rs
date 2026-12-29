//! Prints pages one after another.

use std::fmt;
use std::sync::Arc;

use blatt_render::{CancelToken, Priority, Renderer, Size, TileRequest};

use crate::paper::{Area, EDGE, Paper, Placement};
use crate::picture::{Canvas, Picture};

/// Most pixels to put together before they go to the printer.
///
/// All common sheets are below this at 600 dpi, up to Legal with 43 million pixels, and so go
/// to the printer in one piece. Larger ones come in strips. It takes one byte per pixel for
/// pages without colors, otherwise three.
const MAX_PIXELS: u64 = 48_000_000;

/// Why nothing, or not everything, has been printed, worded for the user.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum Error {
    /// The user has stopped it, here or in the queue of the printer.
    Cancelled,
    /// There is no printer to choose from.
    NoPrinter,
    /// The driver tells nothing sensible about the paper.
    NoPaper,
    /// The document cannot be opened again for printing.
    Unreadable(String),
    /// Not one of the pages could be drawn.
    NothingDrawn,
    /// The printer or its queue has failed, in the words of the operating system.
    Printer(String),
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Cancelled => f.write_str("Printing was cancelled."),
            Self::NoPrinter => {
                f.write_str("There is no printer. Add one in the settings of the system.")
            }
            Self::NoPaper => f.write_str("The printer does not tell the size of its paper."),
            Self::Unreadable(reason) => write!(f, "The document cannot be read: {reason}"),
            Self::NothingDrawn => f.write_str("The pages cannot be drawn."),
            Self::Printer(reason) => write!(f, "The printer reports: {reason}"),
        }
    }
}

impl std::error::Error for Error {}

/// A document on its way to a printer.
///
/// Dropping it before [`finish`](Self::finish) gives the document up.
pub trait Printer {
    /// Begins a page on paper that is wide or high, if there is a choice.
    ///
    /// # Errors
    ///
    /// Fails if the printer does not take the page.
    fn begin_page(&mut self, is_wide: bool) -> Result<Paper, Error>;

    /// Draws `picture` so that it fills `area`.
    ///
    /// # Errors
    ///
    /// Fails if the printer does not take the picture.
    fn draw(&mut self, picture: &Picture<'_>, area: Area) -> Result<(), Error>;

    /// Ends the page.
    ///
    /// # Errors
    ///
    /// Fails if the page does not reach the printer or its queue.
    fn end_page(&mut self) -> Result<(), Error>;

    /// Ends the document, which can then be printed as a whole.
    ///
    /// # Errors
    ///
    /// Fails if the document does not reach the printer or its queue.
    fn finish(self) -> Result<(), Error>;
}

/// What has been printed.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Printed {
    /// Sides with a page on them.
    pub sides: usize,
    /// Pages that could not be drawn, or only in part. Counted from 0, each of them once.
    pub failed: Vec<u32>,
}

/// Prints one page per item of `sides`; `None` stands for a side that stays empty.
///
/// Before each side, `progress` gets the number of those that are done, and once more when all
/// of them are, because closing the document can take a while. There is never more than one page
/// in memory, or a strip of it, whatever the length of the document.
///
/// # Errors
///
/// Fails if the document cannot be opened, if the printer fails, if `cancel` is set, or if no
/// page can be drawn. The printer then gives up the whole document.
pub fn print<R: Renderer, P: Printer>(
    renderer: &R,
    data: &Arc<[u8]>,
    sides: impl Iterator<Item = Option<u32>>,
    mut printer: P,
    cancel: &CancelToken,
    mut progress: impl FnMut(usize),
) -> Result<Printed, Error> {
    let open = || {
        let doc = renderer.open(Arc::clone(data));
        doc.map_err(|e| Error::Unreadable(e.to_string()))
    };
    let mut doc = open()?;
    let mut printed = Printed::default();
    let mut is_wide = false;
    let (mut done, mut drawn) = (0, 0);
    for side in sides {
        progress(done);
        let size = side.map(|page| page_size(renderer, &doc, page));
        if let Some(Some(size)) = size {
            is_wide = size.width > size.height;
        }
        if cancel.is_cancelled() {
            return Err(Error::Cancelled);
        }
        let paper = printer.begin_page(is_wide)?;
        if !paper.is_usable() {
            return Err(Error::NoPaper);
        }
        if let (Some(page), Some(size)) = (side, size) {
            printed.sides += 1;
            let is_drawn = match size {
                Some(size) => {
                    let placed = Placement::new(size, &paper);
                    draw(renderer, &doc, page, &placed, &mut printer, cancel)?
                }
                None => false,
            };
            if is_drawn {
                drawn += 1;
            } else {
                if !printed.failed.contains(&page) {
                    printed.failed.push(page);
                }
                // A page that brings the renderer down takes its document along.
                doc = open()?;
            }
        }
        printer.end_page()?;
        done += 1;
    }
    if drawn == 0 {
        return Err(Error::NothingDrawn);
    }
    progress(done);
    printer.finish()?;
    Ok(printed)
}

fn page_size<R: Renderer>(renderer: &R, doc: &R::Doc, page: u32) -> Option<Size> {
    let is_usable = |side: f32| side.is_finite() && side > 0.0;
    let size = renderer.page_size(doc, page).ok()?;
    (is_usable(size.width) && is_usable(size.height)).then_some(size)
}

/// Draws a page strip by strip and returns whether the renderer has managed all of them.
fn draw<R: Renderer, P: Printer>(
    renderer: &R,
    doc: &R::Doc,
    page: u32,
    placed: &Placement,
    printer: &mut P,
    cancel: &CancelToken,
) -> Result<bool, Error> {
    for strip in placed.strips(MAX_PIXELS) {
        let mut canvas = Canvas::new(strip.width, strip.height);
        for tile in &strip.tiles {
            let request = TileRequest {
                page,
                scale: placed.scale,
                edge: EDGE,
                col: tile.col,
                row: tile.row,
                // Nobody sees them, so the renderer may tidy up between any two of them.
                priority: Priority::Neighbor,
            };
            match renderer.render_tile(doc, &request, cancel) {
                Ok(Some(pixels)) => canvas.paste(&pixels, (tile.x, tile.y), placed.is_turned),
                Ok(None) => return Err(Error::Cancelled),
                Err(_) => return Ok(false),
            }
        }
        for (y, picture) in canvas.parts() {
            let area = placed.area(strip.top + y, picture.height);
            // A printer with fewer dots than pixels can have none for a thin line.
            if area.width > 0 && area.height > 0 {
                printer.draw(&picture, area)?;
            }
        }
    }
    Ok(true)
}
