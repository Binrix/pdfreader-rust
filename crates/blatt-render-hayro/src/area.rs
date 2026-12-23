//! Parts of a page, in pixels.

use blatt_render::TileGrid;
use hayro::kurbo::Rect;

use crate::Error;

/// A rectangle of whole pixels on a page.
///
/// vello_cpu allows no more than 65,535 pixels per side.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Area {
    pub x: u32,
    pub y: u32,
    pub width: u16,
    pub height: u16,
}

impl Area {
    /// Returns the area of the tile at `col`, `row`.
    ///
    /// # Errors
    ///
    /// Returns an error if the tile lies outside of `grid` or is too large.
    pub fn of_tile(grid: &TileGrid, col: u32, row: u32) -> Result<Self, Error> {
        let (width, height) = grid.tile_size(col, row);
        if width == 0 || height == 0 {
            return Err(Error::TileOutOfRange);
        }
        Ok(Self {
            x: col * grid.edge,
            y: row * grid.edge,
            width: u16::try_from(width).map_err(|_| Error::TileTooLarge)?,
            height: u16::try_from(height).map_err(|_| Error::TileTooLarge)?,
        })
    }

    /// Returns this tile together with all others under `rect` that are no more
    /// than `reach` tiles away.
    ///
    /// Returns `None` if that is too large for one area.
    pub fn widened(&self, rect: Rect, reach: u32, grid: &TileGrid) -> Option<Self> {
        let edge = grid.edge;
        let span = |start: u32, from: f64, to: f64, total: u32| {
            let tile = start / edge;
            // The tile stays in, even if a damaged file gives `rect` no sensible numbers.
            let first = (from / f64::from(edge)) as u32;
            let first = first.clamp(tile.saturating_sub(reach), tile);
            let end = (to / f64::from(edge)).ceil() as u32;
            let end = end.clamp(tile + 1, tile + 1 + reach);
            let from = first * edge;
            let to = end.saturating_mul(edge).min(total);
            Some((from, u16::try_from(to - from).ok()?))
        };
        let (x, width) = span(self.x, rect.x0, rect.x1, grid.width_px)?;
        let (y, height) = span(self.y, rect.y0, rect.y1, grid.height_px)?;
        Some(Self {
            x,
            y,
            width,
            height,
        })
    }

    pub fn contains(&self, other: &Self) -> bool {
        self.rect().contains_rect(other.rect())
    }

    /// Returns the area for calculations with other shapes.
    pub fn rect(&self) -> Rect {
        let (x, y) = (f64::from(self.x), f64::from(self.y));
        Rect::new(x, y, x + f64::from(self.width), y + f64::from(self.height))
    }
}

#[cfg(test)]
mod tests {
    use blatt_render::Size;

    use super::*;

    /// 10 by 20 tiles, the last ones cut off.
    fn grid() -> TileGrid {
        let page = Size {
            width: 950.0,
            height: 1990.0,
        };
        TileGrid::with_edge(page, 1.0, 100)
    }

    fn area(x: u32, y: u32, width: u16, height: u16) -> Area {
        Area {
            x,
            y,
            width,
            height,
        }
    }

    #[test]
    fn tiles_are_areas_of_the_grid() {
        let tile = |col, row| Area::of_tile(&grid(), col, row);
        assert_eq!(tile(0, 0), Ok(area(0, 0, 100, 100)));
        assert_eq!(tile(9, 19), Ok(area(900, 1900, 50, 90)));
        assert_eq!(tile(10, 0), Err(Error::TileOutOfRange));
    }

    #[test]
    fn widens_to_whole_tiles_within_reach() {
        let grid = grid();
        let tile = Area::of_tile(&grid, 5, 5).unwrap();
        let widened = |rect| tile.widened(rect, 4, &grid);
        let small = Rect::new(510.0, 520.0, 530.0, 540.0);
        assert_eq!(widened(small), Some(tile));
        let some = Rect::new(399.0, 500.0, 600.0, 701.0);
        assert_eq!(widened(some), Some(area(300, 500, 300, 300)));
        let page = Rect::new(-50.0, 0.0, 2000.0, 2000.0);
        assert_eq!(widened(page), Some(area(100, 100, 850, 900)));
        for broken in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
            let rect = Rect::new(broken, broken, broken, broken);
            assert!(widened(rect).is_some_and(|area| area.contains(&tile)));
        }
    }

    #[test]
    fn does_not_widen_beyond_the_limit_of_vello() {
        let page = Size {
            width: 90_000.0,
            height: 90_000.0,
        };
        let grid = TileGrid::with_edge(page, 1.0, 10_000);
        let tile = Area::of_tile(&grid, 4, 4).unwrap();
        assert_eq!(tile.widened(tile.rect(), 4, &grid), Some(tile));
        let everything = Rect::new(0.0, 0.0, 90_000.0, 90_000.0);
        assert_eq!(tile.widened(everything, 4, &grid), None);
    }
}
