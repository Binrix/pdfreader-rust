//! Prints documents page by page.
//!
//! Every page is rendered at the resolution of the printer, fitted to the paper
//! and handed over in pieces, so the memory needed depends on neither the
//! length of the document nor the size of the paper. What the renderer draws is
//! the document itself: nothing of the window it is shown in gets here.
//!
//! [`print()`] works with any [`Printer`]. The one there is belongs to Windows:
//! [`choose`] shows its dialog, and [`WindowsPrinter`] draws with GDI. Other
//! systems have none yet.

mod job;
mod order;
mod paper;
mod picture;
#[cfg(windows)]
mod windows;

pub use job::{Error, Printed, Printer, print};
pub use order::{Copies, Selection, sides};
pub use paper::{Area, Paper, Placement};
pub use picture::Picture;
#[cfg(windows)]
pub use windows::{Choice, Offer, Owner, Target, WindowsPrinter, choose};
