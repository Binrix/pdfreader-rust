//! Checks that hold for every [`Renderer`], whatever draws the pages.
//!
//! They panic like a test does, with a message about what is wrong.

use std::sync::Arc;

use blatt_render::{
    CancelToken, DEFAULT_TILE_EDGE, PdfFile, Priority, Renderer, Size, Tile, TileGrid, TileRequest,
};

use crate::pdf;

/// Content that covers the top-left quarter of an A4 page in black.
pub const BLACK_CORNER: &str = "0 0 0 rg 0 421 297.5 421 re f";

/// Content that covers every page in black, and more than that.
pub const BLACK_PAGE: &str = "0 g -999 -999 3000 3000 re f";

/// Writes one A4 page with a black rectangle over the top-left quarter.
pub fn a4_with_black_corner() -> Arc<[u8]> {
    pdf::a4("", BLACK_CORNER)
}

/// Asks for a visible tile of the usual size of the first page, at one pixel per point.
pub fn request(col: u32, row: u32) -> TileRequest {
    TileRequest {
        page: 0,
        scale: 1.0,
        edge: DEFAULT_TILE_EDGE,
        col,
        row,
        priority: Priority::Visible,
    }
}

/// Asks for the first page in one piece.
pub fn whole_page(scale: f32) -> TileRequest {
    TileRequest {
        scale,
        edge: 32_768,
        ..request(0, 0)
    }
}

/// Renders a tile that has to exist and that nobody cancels.
pub fn render<R: Renderer>(renderer: &R, doc: &R::Doc, req: &TileRequest) -> Tile {
    renderer
        .render_tile(doc, req, &CancelToken::new())
        .unwrap()
        .expect("nobody has cancelled the tile")
}

/// Returns the color of a pixel.
pub fn pixel(tile: &Tile, x: u32, y: u32) -> [u8; 4] {
    let i = ((y * tile.width + x) * 4) as usize;
    tile.rgba[i..i + 4].try_into().unwrap()
}

/// Checks the number and size of pages; `no_page_1` is the error for one page too many.
pub fn check_page_size<R: Renderer<Error: PartialEq>>(renderer: &R, no_page_1: &R::Error) {
    let doc = renderer
        .open(&PdfFile::new(a4_with_black_corner()))
        .unwrap();
    assert_eq!(renderer.page_count(&doc), 1);
    let a4 = Size {
        width: 595.0,
        height: 842.0,
    };
    assert_eq!(renderer.page_size(&doc, 0).unwrap(), a4);
    assert_eq!(&renderer.page_size(&doc, 1).unwrap_err(), no_page_1);
}

/// Checks that each tile shows its own part of the page and ends where the page does.
pub fn check_tile_places<R: Renderer>(renderer: &R) {
    let doc = renderer
        .open(&PdfFile::new(a4_with_black_corner()))
        .unwrap();
    let tile = |col, row| render(renderer, &doc, &request(col, row));

    let top_left = tile(0, 0);
    assert_eq!((top_left.width, top_left.height), (256, 256));
    assert_eq!(pixel(&top_left, 10, 10), [0, 0, 0, 255]);

    // The rectangle ends at x = 297.5, inside tile column 1.
    let edge = tile(1, 0);
    assert_eq!(pixel(&edge, 10, 10), [0, 0, 0, 255]);
    assert_eq!(pixel(&edge, 100, 10), [255, 255, 255, 255]);

    let bottom_right = tile(2, 3);
    assert_eq!((bottom_right.width, bottom_right.height), (83, 74));
    assert_eq!(pixel(&bottom_right, 40, 40), [255, 255, 255, 255]);
}

/// Checks some tiles of an A4 page against `page`, the same page rendered in one piece.
pub fn check_tiles_match<R: Renderer>(renderer: &R, doc: &R::Doc, page: &Tile) {
    let scale = page.scale;
    let size = |points: f32| (points * scale).ceil() as u32;
    assert_eq!((page.width, page.height), (size(595.0), size(842.0)));
    for (col, row) in [(1, 0), (2, 3), (1, 1), (0, 1), (1, 2)] {
        let req = TileRequest {
            scale,
            ..request(col, row)
        };
        let tile = render(renderer, doc, &req);
        for y in 0..tile.height {
            for x in 0..tile.width {
                let (px, py) = (col * DEFAULT_TILE_EDGE + x, row * DEFAULT_TILE_EDGE + y);
                assert_eq!(
                    pixel(&tile, x, y),
                    pixel(page, px, py),
                    "tile ({col},{row}) at ({x},{y}), scale {scale}"
                );
            }
        }
    }
}

/// Checks that a document showing [`BLACK_PAGE`] is black up to every edge.
pub fn check_black_edges<R: Renderer>(
    renderer: &R,
    doc: &R::Doc,
    scales: impl IntoIterator<Item = f32>,
) {
    for scale in scales {
        let tile = render(renderer, doc, &whole_page(scale));
        let grid = TileGrid::new(renderer.page_size(doc, 0).unwrap(), scale);
        assert_eq!((tile.width, tile.height), (grid.width_px, grid.height_px));
        let (right, bottom) = (tile.width - 1, tile.height - 1);
        let across = (0..=right).flat_map(|x| [(x, 0), (x, bottom)]);
        let down = (0..=bottom).flat_map(|y| [(0, y), (right, y)]);
        for (x, y) in across.chain(down) {
            assert_eq!(
                pixel(&tile, x, y),
                [0, 0, 0, 255],
                "({x}, {y}) of {right} x {bottom} at {scale}"
            );
        }
    }
}

/// Checks that cancelled tiles are left out and that `no_tile` is the error for one
/// beyond the page.
pub fn check_refused_tiles<R: Renderer<Error: PartialEq>>(renderer: &R, no_tile: &R::Error) {
    let doc = renderer
        .open(&PdfFile::new(a4_with_black_corner()))
        .unwrap();
    let cancel = CancelToken::new();
    cancel.cancel();
    let cancelled = renderer.render_tile(&doc, &request(0, 0), &cancel);
    assert!(cancelled.unwrap().is_none());

    let beyond = renderer.render_tile(&doc, &request(9, 9), &CancelToken::new());
    assert_eq!(&beyond.unwrap_err(), no_tile);
}
