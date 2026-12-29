//! Where a page goes on the paper.

use blatt_render::{Size, TileGrid};

/// Most dots per inch to render.
///
/// More cannot be seen on paper, but a page takes four times the memory and time with every
/// doubling. Printers that have more get every pixel as a block of several dots.
const MAX_DPI: u32 = 600;

/// Edge length of the tiles in which a page is rendered, in pixels.
///
/// Each takes 16 MB. Smaller ones take longer, larger ones save little time.
pub const EDGE: u32 = 2048;

/// A sheet of paper as the printer sees it, in dots.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Paper {
    /// The whole sheet.
    pub size: (u32, u32),
    /// How far the part that can be printed on is from the left and the top edge.
    pub margin: (u32, u32),
    /// Size of that part.
    pub printable: (u32, u32),
    /// Dots per inch across and down.
    pub dpi: (u32, u32),
}

impl Paper {
    /// Returns whether a page fits on it at all; drivers can claim anything.
    pub fn is_usable(&self) -> bool {
        let (width, height) = self.printable;
        width > 0 && height > 0 && self.dpi.0 > 0 && self.dpi.1 > 0
    }
}

/// A rectangle in dots, seen from the corner of the part that can be printed on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Area {
    pub x: u32,
    pub y: u32,
    pub width: u32,
    pub height: u32,
}

/// A part of a page that goes to the printer in one piece, as wide as the page.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Strip {
    /// Rows of pixels above it.
    pub top: u32,
    pub width: u32,
    pub height: u32,
    pub tiles: Vec<PlacedTile>,
}

/// A tile of the grid and where its upper left corner is in the strip.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PlacedTile {
    pub col: u32,
    pub row: u32,
    pub x: u32,
    pub y: u32,
}

/// A page on a sheet, as large as possible and in the middle.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Placement {
    /// Whether the page is turned to the left, because it is larger that way.
    pub is_turned: bool,
    /// Pixels per point.
    pub scale: f32,
    /// The tiles in which the page is rendered, before it is turned.
    pub grid: TileGrid,
    /// Dots per pixel across and down.
    dots: (f64, f64),
    corner: (u32, u32),
}

impl Placement {
    /// Fits a page into the part of `paper` that can be printed on.
    pub fn new(page: Size, paper: &Paper) -> Self {
        let dpi = resolution(paper.dpi.0.min(paper.dpi.1));
        let dots = (f64::from(paper.dpi.0) / dpi, f64::from(paper.dpi.1) / dpi);
        let room = (
            (f64::from(paper.printable.0) / dots.0).floor().max(1.0),
            (f64::from(paper.printable.1) / dots.1).floor().max(1.0),
        );
        let fit = |(width, height): (f64, f64)| {
            (width / f64::from(page.width)).min(height / f64::from(page.height))
        };
        let (upright, turned) = (fit(room), fit((room.1, room.0)));
        // Nothing is gained by turning a page that is as good as square.
        let is_turned = turned > upright * 1.001;
        let scale = if is_turned { turned } else { upright } as f32;
        let grid = TileGrid::with_edge(page, scale, EDGE);

        let mut placed = Self {
            is_turned,
            scale,
            grid,
            dots,
            corner: (0, 0),
        };
        let page = placed.area(0, placed.size().1);
        let middle = |paper: u32, margin: u32, printable: u32, page: u32| {
            // The margins can differ. The page is in the middle of the sheet as far as they allow.
            let start = (paper.saturating_sub(page) / 2).saturating_sub(margin);
            start.min(printable.saturating_sub(page))
        };
        placed.corner = (
            middle(paper.size.0, paper.margin.0, paper.printable.0, page.width),
            middle(paper.size.1, paper.margin.1, paper.printable.1, page.height),
        );
        placed
    }

    /// Returns width and height of the page on the paper in pixels.
    fn size(&self) -> (u32, u32) {
        let (width, height) = (self.grid.width_px, self.grid.height_px);
        if self.is_turned {
            (height, width)
        } else {
            (width, height)
        }
    }

    /// Divides the page into strips of whole tiles, from top to bottom.
    ///
    /// None has more than `most` pixels, unless a single row of tiles does.
    pub fn strips(&self, most: u64) -> Vec<Strip> {
        let grid = &self.grid;
        let (width, _) = self.size();
        // Turned to the left, the right column of tiles is the upper row.
        let (rows, cols) = if self.is_turned {
            (grid.cols, grid.rows)
        } else {
            (grid.rows, grid.cols)
        };
        let mut strips: Vec<Strip> = Vec::new();
        let mut top = 0;
        for row in 0..rows {
            let place = |i: u32| {
                if self.is_turned {
                    (grid.cols - 1 - row, i)
                } else {
                    (i, row)
                }
            };
            let (first_col, first_row) = place(0);
            let size = grid.tile_size(first_col, first_row);
            let height = if self.is_turned { size.0 } else { size.1 };
            let fits = |strip: &Strip| u64::from(strip.height + height) * u64::from(width) <= most;
            if !strips.last().is_some_and(fits) {
                strips.push(Strip {
                    top,
                    width,
                    height: 0,
                    tiles: Vec::new(),
                });
            }
            if let Some(strip) = strips.last_mut() {
                let y = strip.height;
                strip.tiles.extend((0..cols).map(|i| {
                    let (col, row) = place(i);
                    PlacedTile {
                        col,
                        row,
                        x: i * grid.edge,
                        y,
                    }
                }));
                strip.height += height;
            }
            top += height;
        }
        strips
    }

    /// Returns where `height` rows of pixels go that begin at `top`. Neighbors share their edges.
    pub fn area(&self, top: u32, height: u32) -> Area {
        let dot = |pixel: u32, dots: f64| (f64::from(pixel) * dots).round() as u32;
        let (upper, lower) = (dot(top, self.dots.1), dot(top + height, self.dots.1));
        Area {
            x: self.corner.0,
            y: self.corner.1 + upper,
            width: dot(self.size().0, self.dots.0),
            height: lower - upper,
        }
    }
}

/// Returns the dots per inch to render for a printer with `dpi`.
///
/// Dividing by a whole number keeps all pixels the same size.
fn resolution(dpi: u32) -> f64 {
    f64::from(dpi) / f64::from(dpi.div_ceil(MAX_DPI).max(1))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Points per inch.
    const POINTS: f64 = 72.0;

    const A4: Size = size(595.276, 841.89);

    const fn size(width: f32, height: f32) -> Size {
        Size { width, height }
    }

    /// A4 at 600 dpi with margins of 100 dots on the left and right, 150 above and 300 below.
    const PAPER: Paper = Paper {
        size: (4960, 7016),
        margin: (100, 150),
        printable: (4760, 6566),
        dpi: (600, 600),
    };

    fn turned(paper: Paper) -> Paper {
        let swap = |(a, b)| (b, a);
        Paper {
            size: swap(paper.size),
            margin: swap(paper.margin),
            printable: swap(paper.printable),
            dpi: swap(paper.dpi),
        }
    }

    /// Returns how much larger than in the document a page is on paper.
    fn enlargement(placed: &Placement, paper: &Paper) -> f64 {
        f64::from(placed.scale) * POINTS / resolution(paper.dpi.0.min(paper.dpi.1))
    }

    fn whole(placed: &Placement) -> Area {
        placed.area(0, placed.size().1)
    }

    #[test]
    fn pages_keep_their_shape_and_stay_off_the_margins() {
        let papers = [
            PAPER,
            turned(PAPER),
            Paper {
                dpi: (300, 300),
                ..PAPER
            },
            Paper {
                dpi: (1200, 1200),
                ..PAPER
            },
            Paper {
                dpi: (1200, 600),
                size: (9920, 7016),
                printable: (9520, 6566),
                ..PAPER
            },
            Paper {
                dpi: (720, 1440),
                ..PAPER
            },
            Paper {
                size: (640, 1800),
                margin: (12, 0),
                printable: (616, 1800),
                dpi: (203, 203),
            },
        ];
        let pages = [
            A4,
            size(841.89, 595.276),
            size(612.0, 792.0),
            size(362.8, 272.1),
            size(2383.9, 3370.4),
            size(100.0, 100.0),
            size(14_400.0, 20.0),
        ];
        for paper in papers {
            for page in pages {
                let placed = Placement::new(page, &paper);
                let area = whole(&placed);
                let context = format!("{page:?} on {paper:?}: {placed:?}");
                assert!(area.x + area.width <= paper.printable.0, "{context}");
                assert!(area.y + area.height <= paper.printable.1, "{context}");
                // It touches two margins, up to the last pixel.
                let pixel = (placed.dots.0.ceil() as u32, placed.dots.1.ceil() as u32);
                assert!(
                    area.width + pixel.0 >= paper.printable.0
                        || area.height + pixel.1 >= paper.printable.1,
                    "{context}"
                );
                let inches = |dots: u32, dpi: u32| f64::from(dots) / f64::from(dpi);
                let (across, down) = (
                    inches(area.width, paper.dpi.0),
                    inches(area.height, paper.dpi.1),
                );
                let (across, down) = if placed.is_turned {
                    (down, across)
                } else {
                    (across, down)
                };
                let scale = enlargement(&placed, &paper) / POINTS;
                // No side is more than a pixel longer than the scale says.
                let one = 1.5 / resolution(paper.dpi.0.min(paper.dpi.1));
                assert!(
                    (across - f64::from(page.width) * scale).abs() <= one,
                    "{context}"
                );
                assert!(
                    (down - f64::from(page.height) * scale).abs() <= one,
                    "{context}"
                );
            }
        }
    }

    #[test]
    fn the_page_is_in_the_middle_of_the_sheet_unless_a_margin_is_in_the_way() {
        // A slide is as wide as possible, and in the middle from top to bottom.
        let area = whole(&Placement::new(size(400.0, 401.0), &PAPER));
        assert_eq!(area.x, 0);
        let above = area.y + PAPER.margin.1;
        let below = PAPER.size.1 - above - area.height;
        assert!(above.abs_diff(below) <= 1, "{above} and {below}");
        // A4 fills the height, and the lower margin pushes it up.
        let area = whole(&Placement::new(A4, &PAPER));
        assert_eq!((area.y, area.height), (0, PAPER.printable.1));
    }

    #[test]
    fn without_margins_a_page_keeps_its_size() {
        let paper = Paper {
            margin: (0, 0),
            printable: PAPER.size,
            ..PAPER
        };
        let placed = Placement::new(A4, &paper);
        assert!((enlargement(&placed, &paper) - 1.0).abs() < 0.001);
        assert_eq!((placed.grid.cols, placed.grid.rows), (3, 4));
    }

    #[test]
    fn pages_are_turned_only_if_that_makes_them_larger() {
        let wide = size(842.0, 595.0);
        assert!(Placement::new(wide, &PAPER).is_turned);
        assert!(Placement::new(A4, &turned(PAPER)).is_turned);
        for (page, paper) in [
            (A4, PAPER),
            (wide, turned(PAPER)),
            (size(500.0, 500.0), PAPER),
            (size(500.0, 500.0), turned(PAPER)),
        ] {
            assert!(!Placement::new(page, &paper).is_turned, "{page:?}");
        }
    }

    #[test]
    fn strips_meet_without_gaps_and_have_all_tiles() {
        let rough = Paper {
            dpi: (1000, 700),
            ..PAPER
        };
        for paper in [PAPER, rough, turned(PAPER)] {
            let placed = Placement::new(A4, &paper);
            let grid = placed.grid;
            for (most, count) in [
                (u64::MAX, 1),
                (
                    0,
                    if placed.is_turned {
                        grid.cols
                    } else {
                        grid.rows
                    },
                ),
            ] {
                let strips = placed.strips(most);
                assert_eq!(strips.len(), count as usize);
                let (mut row, mut dots) = (0, whole(&placed).y);
                for strip in &strips {
                    assert_eq!((strip.top, strip.width), (row, placed.size().0));
                    let area = placed.area(strip.top, strip.height);
                    assert_eq!(area.y, dots);
                    row += strip.height;
                    dots += area.height;
                }
                assert_eq!(row, placed.size().1);
                assert_eq!(dots, whole(&placed).y + whole(&placed).height);
                let tiles = strips.iter().flat_map(|strip| &strip.tiles);
                let mut tiles: Vec<_> = tiles.map(|tile| (tile.col, tile.row)).collect();
                tiles.sort();
                tiles.dedup();
                assert_eq!(tiles.len(), grid.count() as usize);
            }
        }
    }

    #[test]
    fn strips_are_as_large_as_allowed() {
        // 4,642 pixels wide, and four rows of tiles high.
        let placed = Placement::new(A4, &PAPER);
        let width = u64::from(placed.size().0);
        let heights = |most| -> Vec<u32> {
            let strips = placed.strips(most);
            strips.iter().map(|strip| strip.height).collect()
        };
        assert_eq!(heights(width * 4096), [4096, 2470]);
        assert_eq!(heights(width * 4095), [2048, 2048, 2470]);
    }

    #[test]
    fn a_turned_page_has_its_top_on_the_left() {
        // 6,566 by 4,640 pixels, or four by three tiles.
        let placed = Placement::new(size(842.0, 595.0), &PAPER);
        assert_eq!((placed.grid.cols, placed.grid.rows), (4, 3));
        let strips = placed.strips(0);
        let place = |strip: usize, tile: usize| {
            let tile = strips[strip].tiles[tile];
            (tile.col, tile.row, tile.x, tile.y)
        };
        assert_eq!((place(0, 0), place(0, 2)), ((3, 0, 0, 0), (3, 2, 4096, 0)));
        assert_eq!((place(3, 0), place(3, 2)), ((0, 0, 0, 0), (0, 2, 4096, 0)));
        let heights: Vec<u32> = strips.iter().map(|strip| strip.height).collect();
        assert_eq!(heights, [422, 2048, 2048, 2048]);
        let one = placed.strips(u64::MAX);
        assert_eq!(one[0].tiles[3].y, 422);
    }

    #[test]
    fn no_more_than_600_dots_per_inch_are_rendered() {
        let pairs = [(203, 203.0), (300, 300.0), (600, 600.0), (720, 360.0)];
        for (dpi, rendered) in
            pairs
                .into_iter()
                .chain([(1200, 600.0), (1440, 480.0), (4800, 600.0)])
        {
            assert_eq!(resolution(dpi), rendered, "{dpi}");
        }
    }

    #[test]
    fn nonsense_from_a_driver_is_noticed() {
        assert!(PAPER.is_usable());
        assert!(
            !Paper {
                dpi: (0, 600),
                ..PAPER
            }
            .is_usable()
        );
        assert!(
            !Paper {
                printable: (4760, 0),
                ..PAPER
            }
            .is_usable()
        );
    }
}
