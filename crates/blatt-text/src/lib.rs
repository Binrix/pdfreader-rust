//! Text and navigation of PDF documents.
//!
//! - [`PageText`]: the characters of a page with their boxes, grouped into
//!   runs, words and lines, and searchable with [`SearchQuery`].
//! - [`SearchText`]: what a search needs of a page, small enough to keep.
//! - [`MatchedText`]: the text around the matches of a search, for a list of them.
//! - [`SelectableText`]: what the mouse points at on a page, and copying an [`Excerpt`].
//! - [`OutlineItem`], [`Destination`], [`Link`] and page labels: everything a
//!   viewer needs to jump around in a document.
//! - [`Permissions`]: whether the document may be printed and its text copied.
//!
//! All results are owned data without lifetimes, so the UI and extensions can
//! keep them, move them to other threads or serialize them. Reading uses
//! hayro-interpret and hayro-syntax but does not go through the
//! `blatt-render` trait, so the render backend stays exchangeable.
//!
//! # Coordinates
//!
//! Positions are in page space: PDF points with the origin at the top-left
//! corner of the visible page (the crop box after `/Rotate`) and y pointing
//! down. This is the space that `blatt-render` tiles cover at scale 1, so a
//! highlight only needs to be multiplied by the zoom factor.

mod context;
mod crypto;
mod document;
mod extract;
mod layout;
mod nav;
mod owner;
mod permissions;
mod search;
mod search_text;
mod select;

pub use blatt_file::PdfFile;
pub use context::MatchedText;
pub use document::TextDocument;
pub use layout::{Line, PageText, TextChar, TextRun, Word};
pub use nav::{Destination, Fit, Link, OutlineItem, Step, Target};
pub use permissions::Permissions;
pub use search::{SearchMatch, SearchQuery};
pub use search_text::{SearchText, TextMatch};
pub use select::{Excerpt, SelectableText};

use std::fmt;

/// A point in page space.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Point {
    pub x: f32,
    pub y: f32,
}

/// An axis-aligned rectangle in page space, with `x0 <= x1` and `y0 <= y1`.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Rect {
    pub x0: f32,
    pub y0: f32,
    pub x1: f32,
    pub y1: f32,
}

impl Rect {
    /// Returns the smallest rectangle containing all `points`, or `None` for no points.
    pub fn from_points(points: impl IntoIterator<Item = Point>) -> Option<Self> {
        let mut points = points.into_iter();
        let first = points.next()?;
        let start = Self {
            x0: first.x,
            y0: first.y,
            x1: first.x,
            y1: first.y,
        };
        Some(points.fold(start, |r, p| Self {
            x0: r.x0.min(p.x),
            y0: r.y0.min(p.y),
            x1: r.x1.max(p.x),
            y1: r.y1.max(p.y),
        }))
    }

    /// Returns the smallest rectangle containing both.
    pub fn union(self, other: Self) -> Self {
        Self {
            x0: self.x0.min(other.x0),
            y0: self.y0.min(other.y0),
            x1: self.x1.max(other.x1),
            y1: self.y1.max(other.y1),
        }
    }

    /// Returns the overlap of both, or `None` if it has no area.
    pub fn intersection(self, other: Self) -> Option<Self> {
        let r = Self {
            x0: self.x0.max(other.x0),
            y0: self.y0.max(other.y0),
            x1: self.x1.min(other.x1),
            y1: self.y1.min(other.y1),
        };
        (r.x0 < r.x1 && r.y0 < r.y1).then_some(r)
    }

    /// Returns the distance between the left and the right side.
    pub fn width(&self) -> f32 {
        self.x1 - self.x0
    }

    /// Returns the distance between the upper and the lower side.
    pub fn height(&self) -> f32 {
        self.y1 - self.y0
    }

    /// Returns `true` if `p` lies inside or on the border.
    pub fn contains(&self, p: Point) -> bool {
        (self.x0..=self.x1).contains(&p.x) && (self.y0..=self.y1).contains(&p.y)
    }
}

/// Error returned by [`TextDocument`].
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum Error {
    /// hayro could not parse or decrypt the document.
    Load(String),
    /// The page index is past the last page.
    PageOutOfRange { page: usize, count: usize },
    /// hayro panicked while interpreting the page, usually on a broken file.
    Interpret { page: usize },
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Load(msg) => write!(f, "cannot load PDF: {msg}"),
            Self::PageOutOfRange { page, count } => {
                write!(f, "page {page} out of range, document has {count} pages")
            }
            Self::Interpret { page } => write!(f, "cannot interpret page {page}"),
        }
    }
}

impl std::error::Error for Error {}
