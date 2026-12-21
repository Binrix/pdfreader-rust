//! Rendering interface of Blatt.
//!
//! Pages are rendered as tiles of [`TILE_SIZE`] pixels, in parallel and
//! cancellable through a [`CancelToken`]. The backend sits behind the
//! [`Renderer`] trait so that PDFium can later be swapped for a pure-Rust
//! renderer without touching callers.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

/// Edge length of a tile in pixels.
pub const TILE_SIZE: u32 = 256;

/// Page size in PDF points (1/72 inch).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Size {
    pub width: f32,
    pub height: f32,
}

/// Urgency of a render request; lower values sort first.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Priority {
    /// Currently on screen.
    Visible,
    /// Just outside the visible area.
    Neighbor,
    /// Shown in the sidebar.
    Thumbnail,
}

/// A request to render one tile.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TileRequest {
    pub page: u32,
    /// Pixels per PDF point; 1.0 is 72 dpi.
    pub scale: f32,
    pub col: u32,
    pub row: u32,
    pub priority: Priority,
}

/// A rendered tile.
#[derive(Debug, Clone)]
pub struct Tile {
    pub page: u32,
    pub scale: f32,
    pub col: u32,
    pub row: u32,
    pub width: u32,
    pub height: u32,
    /// RGBA8 pixels with premultiplied alpha, row-major.
    pub rgba: Vec<u8>,
}

/// Shared cancellation flag for in-flight render requests.
///
/// Clones observe the same flag.
#[derive(Debug, Clone, Default)]
pub struct CancelToken(Arc<AtomicBool>);

impl CancelToken {
    /// Creates a token that is not cancelled.
    pub fn new() -> Self {
        Self::default()
    }

    /// Signals cancellation to every clone of this token.
    pub fn cancel(&self) {
        // Relaxed is enough: the flag carries no data, a late observation only costs a wasted tile.
        self.0.store(true, Ordering::Relaxed);
    }

    /// Returns `true` once [`cancel`](Self::cancel) has been called on any clone.
    pub fn is_cancelled(&self) -> bool {
        self.0.load(Ordering::Relaxed)
    }
}

/// A swappable render backend.
pub trait Renderer: Send + Sync {
    /// Backend-specific document handle.
    type Doc: Send + Sync;
    /// Backend-specific error.
    type Error: std::error::Error + Send + Sync + 'static;

    /// Opens a document from shared bytes.
    ///
    /// # Errors
    ///
    /// Returns an error if the backend cannot parse the document.
    fn open(&self, data: Arc<[u8]>) -> Result<Self::Doc, Self::Error>;

    /// Returns the number of pages.
    fn page_count(&self, doc: &Self::Doc) -> u32;

    /// Returns the size of `page` in PDF points.
    ///
    /// # Errors
    ///
    /// Returns an error if `page` does not exist or cannot be read.
    fn page_size(&self, doc: &Self::Doc, page: u32) -> Result<Size, Self::Error>;

    /// Renders one tile.
    ///
    /// Implementations should check `cancel` between expensive steps and
    /// return `Ok(None)` once it is set.
    ///
    /// # Errors
    ///
    /// Returns an error if the page content cannot be rendered.
    fn render_tile(
        &self,
        doc: &Self::Doc,
        req: &TileRequest,
        cancel: &CancelToken,
    ) -> Result<Option<Tile>, Self::Error>;
}

/// Tile layout of a page at a given scale.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TileGrid {
    pub cols: u32,
    pub rows: u32,
    pub width_px: u32,
    pub height_px: u32,
}

impl TileGrid {
    /// Computes the grid for `page` at `scale`.
    ///
    /// The grid always has at least one tile, even for zero or invalid scales.
    ///
    /// # Examples
    ///
    /// ```
    /// use blatt_render::{Size, TileGrid};
    ///
    /// let a4 = Size { width: 595.0, height: 842.0 };
    /// let grid = TileGrid::new(a4, 1.0);
    /// assert_eq!((grid.cols, grid.rows), (3, 4));
    /// ```
    pub fn new(page: Size, scale: f32) -> Self {
        let width_px = (page.width * scale).ceil().max(1.0) as u32;
        let height_px = (page.height * scale).ceil().max(1.0) as u32;
        Self {
            cols: width_px.div_ceil(TILE_SIZE),
            rows: height_px.div_ceil(TILE_SIZE),
            width_px,
            height_px,
        }
    }

    /// Returns the number of tiles.
    pub fn count(&self) -> u32 {
        self.cols * self.rows
    }

    /// Returns the pixel size of the tile at `col`, `row`.
    ///
    /// Tiles on the right and bottom edge are smaller than [`TILE_SIZE`];
    /// positions outside the grid yield `(0, 0)`.
    pub fn tile_size(&self, col: u32, row: u32) -> (u32, u32) {
        let w = self.width_px.saturating_sub(col * TILE_SIZE).min(TILE_SIZE);
        let h = self
            .height_px
            .saturating_sub(row * TILE_SIZE)
            .min(TILE_SIZE);
        (w, h)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const A4: Size = Size {
        width: 595.0,
        height: 842.0,
    };

    #[test]
    fn grid_for_a4_at_72_dpi() {
        let g = TileGrid::new(A4, 1.0);
        assert_eq!((g.cols, g.rows, g.count()), (3, 4, 12));
        assert_eq!(g.tile_size(0, 0), (256, 256));
        assert_eq!(g.tile_size(2, 3), (595 - 512, 842 - 768));
    }

    #[test]
    fn grid_grows_with_zoom() {
        let g = TileGrid::new(A4, 2.0);
        assert_eq!((g.width_px, g.height_px), (1190, 1684));
        assert_eq!((g.cols, g.rows), (5, 7));
    }

    #[test]
    fn grid_never_empty() {
        let g = TileGrid::new(A4, 0.0);
        assert_eq!(g.count(), 1);
    }

    #[test]
    fn priorities_sort_visible_first() {
        let mut p = vec![Priority::Thumbnail, Priority::Visible, Priority::Neighbor];
        p.sort();
        assert_eq!(
            p,
            [Priority::Visible, Priority::Neighbor, Priority::Thumbnail]
        );
    }

    #[test]
    fn cancel_is_shared_between_clones() {
        let a = CancelToken::new();
        let b = a.clone();
        assert!(!b.is_cancelled());
        a.cancel();
        assert!(b.is_cancelled());
    }
}
