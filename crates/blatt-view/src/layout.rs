//! Continuous vertical page layout in device pixels.

use blatt_render::{Size, TileGrid};

use crate::geom::{Point, Rect};

/// Where one page sits in the document.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PageSlot {
    pub index: u32,
    /// Page size in PDF points.
    pub size: Size,
    /// Page area in document device pixels; always whole pixels.
    pub rect: Rect,
    /// Device pixels per point across the page, see [`TileGrid::scale_x`].
    pub scale_x: f64,
    /// Device pixels per point down the page, see [`TileGrid::scale_y`].
    pub scale_y: f64,
}

/// A position on a page in PDF points, relative to its top-left corner.
///
/// Points in the gap below a page are expressed relative to that page and
/// may lie outside its bounds.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PagePoint {
    pub page: u32,
    pub x: f64,
    pub y: f64,
}

/// Pages stacked top to bottom at one scale.
#[derive(Debug, Clone, PartialEq)]
pub struct Layout {
    scale: f32,
    pages: Vec<PageSlot>,
    width: f64,
    height: f64,
}

impl Layout {
    /// Stacks `sizes` top to bottom at `scale` pixels per point, `gap` pixels apart.
    ///
    /// Pages are centered horizontally and the gap also surrounds the whole
    /// stack. Page sizes come from [`TileGrid`] so they match the pixels a
    /// renderer produces.
    pub fn new(sizes: &[Size], scale: f32, gap: f64) -> Self {
        // Whole-pixel positions keep tiles aligned 1:1 with device pixels.
        let gap = gap.max(0.0).round();
        let grids: Vec<TileGrid> = sizes.iter().map(|&s| TileGrid::new(s, scale)).collect();
        let widest = f64::from(grids.iter().map(|g| g.width_px).max().unwrap_or(0));
        let width = widest + 2.0 * gap;
        let mut y = gap;
        let pages = sizes
            .iter()
            .zip(&grids)
            .enumerate()
            .map(|(i, (&size, grid))| {
                let (w, h) = (f64::from(grid.width_px), f64::from(grid.height_px));
                let rect = Rect::new(((width - w) / 2.0).floor(), y, w, h);
                y += h + gap;
                PageSlot {
                    index: i as u32,
                    size,
                    rect,
                    scale_x: grid.scale_x,
                    scale_y: grid.scale_y,
                }
            })
            .collect();
        Self {
            scale,
            pages,
            width,
            height: y,
        }
    }

    /// Returns the scale in device pixels per PDF point.
    ///
    /// Pages are stretched to whole pixels. Use [`PageSlot::scale_x`] and
    /// [`PageSlot::scale_y`] to convert positions on them.
    pub fn scale(&self) -> f32 {
        self.scale
    }

    /// Returns the document width in device pixels.
    pub fn width(&self) -> f64 {
        self.width
    }

    /// Returns the document height in device pixels.
    pub fn height(&self) -> f64 {
        self.height
    }

    /// Returns all pages in document order.
    pub fn pages(&self) -> &[PageSlot] {
        &self.pages
    }

    /// Returns the page with `index`.
    pub fn page(&self, index: u32) -> Option<&PageSlot> {
        self.pages.get(index as usize)
    }

    /// Returns the pages that overlap `area`, top to bottom.
    pub fn pages_in(&self, area: Rect) -> impl Iterator<Item = &PageSlot> + '_ {
        // Pages are sorted by y, so a binary search skips everything above the area.
        let start = self.pages.partition_point(|p| p.rect.bottom() <= area.y);
        self.pages[start..]
            .iter()
            .take_while(move |p| p.rect.y < area.bottom())
            .filter(move |p| p.rect.intersects(&area))
    }

    /// Converts a document position to a position on the page at or above it.
    ///
    /// Returns `None` for an empty document.
    pub fn to_page(&self, p: Point) -> Option<PagePoint> {
        let i = self
            .pages
            .partition_point(|s| s.rect.y <= p.y)
            .saturating_sub(1);
        let slot = self.pages.get(i)?;
        Some(PagePoint {
            page: slot.index,
            x: (p.x - slot.rect.x) / slot.scale_x,
            y: (p.y - slot.rect.y) / slot.scale_y,
        })
    }

    /// Converts a page position back to document device pixels.
    pub fn from_page(&self, p: PagePoint) -> Option<Point> {
        let slot = self.page(p.page)?;
        Some(Point::new(
            slot.rect.x + p.x * slot.scale_x,
            slot.rect.y + p.y * slot.scale_y,
        ))
    }

    /// Moves `viewport` so it stays inside the document.
    ///
    /// A viewport wider than the document is centered on it; one taller than
    /// the document is aligned to its top. The origin is rounded to whole
    /// pixels.
    pub fn clamp_viewport(&self, viewport: Rect) -> Rect {
        let x = if viewport.width >= self.width {
            (self.width - viewport.width) / 2.0
        } else {
            viewport.x.clamp(0.0, self.width - viewport.width)
        };
        let y = if viewport.height >= self.height {
            0.0
        } else {
            viewport.y.clamp(0.0, self.height - viewport.height)
        };
        Rect {
            x: x.round(),
            y: y.round(),
            ..viewport
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const A4: Size = Size {
        width: 595.0,
        height: 842.0,
    };
    const WIDE: Size = Size {
        width: 842.0,
        height: 595.0,
    };

    #[test]
    fn pages_stack_with_gap_and_center() {
        let l = Layout::new(&[A4, WIDE, A4], 1.0, 10.0);
        assert_eq!(l.width(), 842.0 + 20.0);
        let r: Vec<Rect> = l.pages().iter().map(|p| p.rect).collect();
        assert_eq!(r[0], Rect::new(133.0, 10.0, 595.0, 842.0));
        assert_eq!(r[1], Rect::new(10.0, 862.0, 842.0, 595.0));
        assert_eq!(r[2].y, 862.0 + 595.0 + 10.0);
        assert_eq!(l.height(), r[2].bottom() + 10.0);
    }

    #[test]
    fn scale_includes_device_pixels() {
        // 150 % zoom on a 125 % display: 1.875 device pixels per point.
        let l = Layout::new(&[A4], 1.5 * 1.25, 0.0);
        assert_eq!(l.pages()[0].rect.width, (595.0f32 * 1.875).ceil() as f64);
    }

    #[test]
    fn pages_in_finds_only_overlapping_pages() {
        let l = Layout::new(&[A4; 10], 1.0, 10.0);
        let found: Vec<u32> = l
            .pages_in(Rect::new(0.0, 1700.0, 800.0, 900.0))
            .map(|p| p.index)
            .collect();
        assert_eq!(found, [1, 2, 3]);
        assert_eq!(l.pages_in(Rect::new(0.0, 0.0, 800.0, 5.0)).count(), 0);
    }

    #[test]
    fn page_points_round_trip() {
        let a = Layout::new(&[A4; 3], 1.0, 10.0);
        let p = a.to_page(Point::new(300.0, 1000.0)).unwrap();
        assert_eq!(p.page, 1);
        let b = Layout::new(&[A4; 3], 2.0, 20.0);
        let q = b.from_page(p).unwrap();
        assert_eq!(b.to_page(q), Some(p));
    }

    #[test]
    fn corners_of_a_page_stay_its_corners_at_every_scale() {
        let size = Size {
            width: 595.276,
            height: 841.89,
        };
        for scale in [0.3, 1.0, 1.6666667, 2.93] {
            let l = Layout::new(&[size; 2], scale, 10.0);
            let page = l.pages()[1].rect;
            let end = PagePoint {
                page: 1,
                x: f64::from(size.width),
                y: f64::from(size.height),
            };
            let p = l.from_page(end).unwrap();
            assert!((p.x - page.right()).abs() < 1e-9 && (p.y - page.bottom()).abs() < 1e-9);
        }
    }

    #[test]
    fn viewport_is_clamped_and_centered() {
        let l = Layout::new(&[A4; 3], 1.0, 10.0);
        let v = l.clamp_viewport(Rect::new(-50.0, 1e9, 1000.0, 500.0));
        assert_eq!(v.x, ((l.width() - 1000.0) / 2.0).round());
        assert_eq!(v.bottom(), l.height());
        let v = l.clamp_viewport(Rect::new(30.4, -5.0, 300.0, 1e6));
        assert_eq!((v.x, v.y), (30.0, 0.0));
    }

    #[test]
    fn empty_document_has_no_pages() {
        let l = Layout::new(&[], 1.0, 10.0);
        assert_eq!(l.to_page(Point::new(0.0, 0.0)), None);
        assert_eq!(l.pages_in(Rect::new(0.0, 0.0, 100.0, 100.0)).count(), 0);
    }
}
