//! Rendering interface of Blatt.
//!
//! Pages are rendered as square tiles, cancellable through a [`CancelToken`].
//! The tile edge length is part of every request, so callers can trade
//! call count against granularity: small tiles cancel quickly, large tiles
//! avoid the fixed per-call cost that backends like PDFium pay on complex
//! pages. The backend sits behind the [`Renderer`] trait: the application
//! renders with hayro, and PDFium is there to compare it with.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

pub use blatt_file::PdfFile;

/// Tile edge length in pixels used by [`TileGrid::new`].
pub const DEFAULT_TILE_EDGE: u32 = 256;

/// Share of its length by which a page may shrink rather than need one more pixel.
///
/// Page sizes and scales are `f32`. A page that is to be 596 pixels wide comes
/// out as 596.00003, and without the tolerance its last column would hold
/// nothing. Up to five roundings are involved: the size of the page, the zoom,
/// the constant for its real size, the scale of the display and the product.
/// This allows for eight. The error grows with the length, and so must the
/// tolerance: at the largest zoom of the viewer, no fixed part of a pixel is enough.
///
/// Nothing is cut off, because the page is fitted to the pixels it gets.
const TOLERANCE: f64 = 4.0 * f32::EPSILON as f64;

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
    ///
    /// The page is stretched to whole pixels, see [`TileGrid::scale_x`].
    pub scale: f32,
    /// Edge length of the tile grid in pixels, as in [`TileGrid::edge`].
    pub edge: u32,
    pub col: u32,
    pub row: u32,
    pub priority: Priority,
}

/// A rendered tile.
#[derive(Debug, Clone)]
pub struct Tile {
    pub page: u32,
    pub scale: f32,
    /// Edge length of the grid this tile belongs to; `col * edge` is its x offset.
    pub edge: u32,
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

    /// Opens a document, with the password that `file` brings along.
    ///
    /// The document shares the bytes with `file`.
    ///
    /// # Errors
    ///
    /// Returns an error if the backend cannot parse the document or if the password is wrong.
    fn open(&self, file: &PdfFile) -> Result<Self::Doc, Self::Error>;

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
///
/// A page rarely ends on a whole pixel. Its size is rounded up, and the page is
/// stretched to it: otherwise its last row and column would be covered only in
/// part, and white would show through at the edges of dark pages. Whoever
/// converts between points and pixels has to use [`scale_x`](Self::scale_x) and
/// [`scale_y`](Self::scale_y) instead of the scale the grid was made for.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TileGrid {
    pub cols: u32,
    pub rows: u32,
    pub width_px: u32,
    pub height_px: u32,
    /// Pixels per PDF point across the page, for a page of exactly `width_px`.
    pub scale_x: f64,
    /// Pixels per PDF point down the page, for a page of exactly `height_px`.
    pub scale_y: f64,
    /// Edge length of a full tile in pixels.
    pub edge: u32,
}

impl TileGrid {
    /// Computes the grid for `page` at `scale` with [`DEFAULT_TILE_EDGE`].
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
        Self::with_edge(page, scale, DEFAULT_TILE_EDGE)
    }

    /// Computes the grid for `page` at `scale` with tiles of `edge` pixels.
    ///
    /// The grid always has at least one tile, even for zero or invalid scales
    /// and edges.
    pub fn with_edge(page: Size, scale: f32, edge: u32) -> Self {
        let (width_px, scale_x) = whole_pixels(page.width, scale);
        let (height_px, scale_y) = whole_pixels(page.height, scale);
        let edge = edge.max(1);
        Self {
            cols: width_px.div_ceil(edge),
            rows: height_px.div_ceil(edge),
            width_px,
            height_px,
            scale_x,
            scale_y,
            edge,
        }
    }

    /// Computes a grid whose single tile covers the whole page at `scale`.
    ///
    /// # Examples
    ///
    /// ```
    /// use blatt_render::{Size, TileGrid};
    ///
    /// let a4 = Size { width: 595.0, height: 842.0 };
    /// assert_eq!(TileGrid::whole_page(a4, 3.0).count(), 1);
    /// ```
    pub fn whole_page(page: Size, scale: f32) -> Self {
        let grid = Self::new(page, scale);
        Self::with_edge(page, scale, grid.width_px.max(grid.height_px))
    }

    /// Returns the number of tiles.
    pub fn count(&self) -> u32 {
        self.cols * self.rows
    }

    /// Returns the pixel size of the tile at `col`, `row`.
    ///
    /// Tiles on the right and bottom edge are smaller than [`edge`](Self::edge);
    /// positions outside the grid yield `(0, 0)`.
    pub fn tile_size(&self, col: u32, row: u32) -> (u32, u32) {
        let span = |total: u32, index: u32| {
            total
                .saturating_sub(index.saturating_mul(self.edge))
                .min(self.edge)
        };
        (span(self.width_px, col), span(self.height_px, row))
    }
}

/// Returns the length of a side in pixels and the pixels per point that fill it exactly.
fn whole_pixels(points: f32, scale: f32) -> (u32, f64) {
    // The product of two `f32` is exact in `f64`, so only the inputs are inaccurate.
    let (points, scale) = (f64::from(points), f64::from(scale));
    let pixels = (points * scale * (1.0 - TOLERANCE)).ceil().max(1.0) as u32;
    let stretched = if points > 0.0 {
        f64::from(pixels) / points
    } else {
        scale
    };
    (pixels, stretched)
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
        assert_eq!(TileGrid::new(A4, 0.0).count(), 1);
        assert_eq!(TileGrid::with_edge(A4, 1.0, 0).edge, 1);
    }

    #[test]
    fn larger_edges_mean_fewer_tiles() {
        let g = TileGrid::with_edge(A4, 2.0, 1024);
        assert_eq!((g.cols, g.rows), (2, 2));
        assert_eq!(g.tile_size(1, 1), (1190 - 1024, 1684 - 1024));
    }

    #[test]
    fn whole_page_is_one_tile_of_page_size() {
        let g = TileGrid::whole_page(A4, 2.0);
        assert_eq!(g.count(), 1);
        assert_eq!(g.tile_size(0, 0), (1190, 1684));
    }

    #[test]
    fn fitted_pages_have_no_superfluous_column() {
        for points in [595.0, 595.276, 612.0, 841.89, 14_400.0, 0.7] {
            let page = Size {
                width: points,
                height: points,
            };
            for display in [1.0_f32, 1.25, 1.5, 1.75, 2.0, 8.0] {
                // The last ones are what the largest zoom makes of an A0 page.
                for px in (1..3000).chain(860_000..860_400) {
                    let zoom = (f64::from(px) / f64::from(points) / f64::from(display)) as f32;
                    let g = TileGrid::new(page, zoom * display);
                    assert_eq!(g.width_px, px, "{points} points at {zoom} x {display}");
                }
            }
        }
    }

    #[test]
    fn pages_end_on_whole_pixels() {
        for (width, height) in [(595.276, 841.89), (612.0, 792.0), (3.3, 2.7), (0.4, 9000.0)] {
            let page = Size { width, height };
            for i in 1..500 {
                let scale = i as f32 * 0.037;
                let g = TileGrid::new(page, scale);
                for (points, pixels, stretched) in [
                    (width, g.width_px, g.scale_x),
                    (height, g.height_px, g.scale_y),
                ] {
                    let exact = f64::from(points) * f64::from(scale);
                    let end = f64::from(pixels);
                    assert!((stretched * f64::from(points) - end).abs() < 1e-9 * end);
                    assert!(
                        (-TOLERANCE * exact..1.0).contains(&(end - exact)),
                        "{points} points at {scale}"
                    );
                }
            }
        }
    }

    #[test]
    fn pages_without_a_size_keep_the_scale() {
        let nothing = Size {
            width: 0.0,
            height: 0.0,
        };
        let g = TileGrid::new(nothing, 2.0);
        assert_eq!((g.width_px, g.height_px), (1, 1));
        assert_eq!((g.scale_x, g.scale_y), (2.0, 2.0));
    }

    #[test]
    fn outside_the_grid_is_empty() {
        let g = TileGrid::new(A4, 1.0);
        assert_eq!(g.tile_size(3, 0), (0, 256));
        assert_eq!(g.tile_size(u32::MAX, u32::MAX), (0, 0));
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
