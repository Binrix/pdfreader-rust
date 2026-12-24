//! Where the pages are, in device pixels: in rows of one or two, one row below the other.

use std::ops::Range;

use blatt_render::{Size, TileGrid};

use crate::geom::{Point, Rect};

/// Which pages stand side by side, and whether several rows of them can be in view.
///
/// The default is one page per row and all rows in one strip.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Arrangement {
    /// Two pages per row, unless the document has only one.
    pub pairs: bool,
    /// With `pairs`, the first page has a row of its own, as the right page of a book.
    pub cover: bool,
    /// Only one row at a time is in view.
    pub paged: bool,
}

impl Arrangement {
    /// Returns the pages in the row of `page`, in a document of `count` pages.
    pub fn row(self, page: u32, count: usize) -> Range<u32> {
        let arrangement = self.within(count);
        arrangement.pages_of(arrangement.row_of(page), count as u32)
    }

    /// Returns what this amounts to in a document of `count` pages.
    pub(crate) fn within(self, count: usize) -> Self {
        Self {
            pairs: self.pairs && count > 1,
            ..self
        }
    }

    /// Returns the number of empty places before the first page.
    fn shift(self) -> u32 {
        u32::from(self.cover)
    }

    fn row_of(self, page: u32) -> u32 {
        if self.pairs {
            (page + self.shift()) / 2
        } else {
            page
        }
    }

    fn pages_of(self, row: u32, count: u32) -> Range<u32> {
        if self.pairs {
            let start = (2 * row).saturating_sub(self.shift());
            start..(2 * row + 2 - self.shift()).min(count)
        } else {
            row..(row + 1).min(count)
        }
    }

    fn rows(self, count: u32) -> u32 {
        if self.pairs {
            (count + self.shift()).div_ceil(2)
        } else {
            count
        }
    }
}

/// The space around pages, in whole device pixels, and the room for a row of them.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Spacing {
    /// Between rows and around all of them.
    pub gap: f64,
    /// Between the two pages of a pair.
    pub spine: f64,
    /// Height of the view, which a row has to itself in a paged arrangement.
    pub view_height: f64,
}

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

/// Pages side by side.
#[derive(Debug, Clone, PartialEq)]
pub struct Row {
    /// Never empty.
    pub pages: Range<u32>,
    /// The area of the pages. If a pair lacks one, its place counts as well, as wide as the
    /// other page.
    pub rect: Rect,
}

/// A position on a page in PDF points, relative to its top-left corner.
///
/// Points outside of all pages are expressed relative to the closest page of
/// the row at or above them and lie outside its bounds.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PagePoint {
    pub page: u32,
    pub x: f64,
    pub y: f64,
}

/// Pages in rows from top to bottom at one scale.
///
/// Nothing here but the constructors takes longer for longer documents, apart from the
/// binary search for a row.
#[derive(Debug, Clone, PartialEq)]
pub struct Layout {
    scale: f32,
    arrangement: Arrangement,
    spacing: Spacing,
    pages: Vec<PageSlot>,
    width: f64,
    height: f64,
}

impl Layout {
    /// Stacks `sizes` top to bottom at `scale` pixels per point, `gap` pixels apart.
    ///
    /// See [`arranged`](Self::arranged).
    pub fn new(sizes: &[Size], scale: f32, gap: f64) -> Self {
        let spacing = Spacing {
            gap,
            ..Spacing::default()
        };
        Self::arranged(sizes, scale, Arrangement::default(), spacing)
    }

    /// Puts `sizes` into rows at `scale` pixels per point.
    ///
    /// Rows are centered horizontally and the gap also surrounds the whole
    /// stack. The pages of a pair begin at the same height. Page sizes come from
    /// [`TileGrid`] so they match the pixels a renderer produces.
    ///
    /// In a paged arrangement every row has at least the height of the view to itself, so
    /// that a view on it shows no other row, and is centered in it.
    pub fn arranged(
        sizes: &[Size],
        scale: f32,
        arrangement: Arrangement,
        spacing: Spacing,
    ) -> Self {
        let arrangement = arrangement.within(sizes.len());
        // Whole-pixel positions keep tiles aligned 1:1 with device pixels.
        let spacing = Spacing {
            gap: spacing.gap.max(0.0).round(),
            spine: spacing.spine.max(0.0).round(),
            view_height: spacing.view_height.max(0.0).ceil(),
        };
        let pages = sizes
            .iter()
            .enumerate()
            .map(|(i, &size)| {
                let grid = TileGrid::new(size, scale);
                let (w, h) = (f64::from(grid.width_px), f64::from(grid.height_px));
                PageSlot {
                    index: i as u32,
                    size,
                    rect: Rect::new(0.0, 0.0, w, h),
                    scale_x: grid.scale_x,
                    scale_y: grid.scale_y,
                }
            })
            .collect();
        let mut layout = Self {
            scale,
            arrangement,
            spacing,
            pages,
            width: 0.0,
            height: 0.0,
        };
        layout.place_rows();
        layout
    }

    /// Puts the pages where they belong; so far only their sizes are right.
    fn place_rows(&mut self) {
        let rows = self.rows();
        let widest = (0..rows).map(|row| self.row_width(row)).fold(0.0, f64::max);
        self.width = widest + 2.0 * self.spacing.gap;
        let mut top = if self.arrangement.paged {
            0.0
        } else {
            self.spacing.gap
        };
        for row in 0..rows {
            let left = ((self.width - self.row_width(row)) / 2.0).floor();
            let height = self.row_height(row);
            let y = top + self.above(height);
            let (range, is_right) = (self.pages_of(row), self.is_cover(row));
            let mut x = left;
            for slot in &mut self.pages[range] {
                if is_right {
                    x += slot.rect.width + self.spacing.spine;
                }
                (slot.rect.x, slot.rect.y) = (x, y);
                x += slot.rect.width + self.spacing.spine;
            }
            top += if self.arrangement.paged {
                self.room_height(height)
            } else {
                height + self.spacing.gap
            };
        }
        self.height = top;
    }

    fn rows(&self) -> u32 {
        self.arrangement.rows(self.pages.len() as u32)
    }

    /// Returns whether a row holds nothing but the first page of a book, which is a right one.
    fn is_cover(&self, row: u32) -> bool {
        self.arrangement.pairs && self.arrangement.cover && row == 0
    }

    /// Returns the positions of the pages in a row.
    fn pages_of(&self, row: u32) -> Range<usize> {
        let pages = self.arrangement.pages_of(row, self.pages.len() as u32);
        pages.start as usize..pages.end as usize
    }

    fn row_width(&self, row: u32) -> f64 {
        match &self.pages[self.pages_of(row)] {
            [left, right] => left.rect.width + self.spacing.spine + right.rect.width,
            [page] if self.arrangement.pairs => 2.0 * page.rect.width + self.spacing.spine,
            [page] => page.rect.width,
            _ => 0.0,
        }
    }

    fn row_height(&self, row: u32) -> f64 {
        let pages = self.pages[self.pages_of(row)].iter();
        pages.map(|p| p.rect.height).fold(0.0, f64::max)
    }

    /// Returns the height that a row of `height` has to itself in a paged arrangement.
    fn room_height(&self, height: f64) -> f64 {
        (height + 2.0 * self.spacing.gap).max(self.spacing.view_height)
    }

    /// Returns how far below the start of its room a row of `height` begins.
    fn above(&self, height: f64) -> f64 {
        if self.arrangement.paged {
            ((self.room_height(height) - height) / 2.0).floor()
        } else {
            0.0
        }
    }

    /// Returns the upper edge of a row.
    fn top(&self, row: u32) -> f64 {
        self.pages[self.pages_of(row).start].rect.y
    }

    fn bottom(&self, row: u32) -> f64 {
        self.top(row) + self.row_height(row)
    }

    /// Returns where the part of the document begins that belongs to a row.
    fn start(&self, row: u32) -> f64 {
        self.top(row) - self.above(self.row_height(row))
    }

    /// Returns the last row that begins at or above `y`, or the first one.
    fn row_at(&self, y: f64) -> Option<u32> {
        let next = first_row(self.rows(), |row| self.start(row) > y);
        (self.rows() > 0).then(|| next.saturating_sub(1))
    }

    fn describe(&self, row: u32) -> Row {
        let pages = self.pages_of(row);
        let first = &self.pages[pages.start].rect;
        let x = if self.is_cover(row) {
            first.x - self.spacing.spine - first.width
        } else {
            first.x
        };
        Row {
            pages: pages.start as u32..pages.end as u32,
            rect: Rect::new(x, first.y, self.row_width(row), self.row_height(row)),
        }
    }

    /// Returns the scale in device pixels per PDF point.
    ///
    /// Pages are stretched to whole pixels. Use [`PageSlot::scale_x`] and
    /// [`PageSlot::scale_y`] to convert positions on them.
    pub fn scale(&self) -> f32 {
        self.scale
    }

    /// Returns how the pages are arranged. A single page is never a pair.
    pub fn arrangement(&self) -> Arrangement {
        self.arrangement
    }

    /// Returns the space around the pages in whole pixels.
    pub fn spacing(&self) -> Spacing {
        self.spacing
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

    /// Returns the row that `page` is in.
    pub fn row_of(&self, page: u32) -> Option<Row> {
        self.page(page)?;
        Some(self.describe(self.arrangement.row_of(page)))
    }

    /// Returns the first row that ends below `y`, or the last one if there is none.
    pub fn row_below(&self, y: f64) -> Option<Row> {
        let row = first_row(self.rows(), |row| self.bottom(row) > y);
        Some(self.describe(row.min(self.rows().checked_sub(1)?)))
    }

    /// Returns the row that a paged arrangement shows in `viewport`, which is the one that
    /// has its upper edge, whatever its height.
    pub fn row_in(&self, viewport: Rect) -> Option<Row> {
        Some(self.describe(self.row_at(viewport.y)?))
    }

    /// Returns the area that a view on `page` stays in: that of its row in a paged
    /// arrangement, the whole document otherwise.
    pub fn room(&self, page: u32) -> Rect {
        let whole = Rect::new(0.0, 0.0, self.width, self.height);
        if !self.arrangement.paged || self.page(page).is_none() {
            return whole;
        }
        let row = self.arrangement.row_of(page);
        let rect = self.describe(row).rect;
        Rect::new(
            rect.x - self.spacing.gap,
            self.start(row),
            rect.width + 2.0 * self.spacing.gap,
            self.room_height(rect.height),
        )
    }

    /// Returns the pages that overlap `area`, in document order.
    pub fn pages_in(&self, area: Rect) -> impl Iterator<Item = &PageSlot> + '_ {
        // Rows are sorted by y, so a binary search skips everything above the area.
        let row = first_row(self.rows(), |row| self.bottom(row) > area.y);
        self.pages[self.pages_of(row).start.min(self.pages.len())..]
            .iter()
            .take_while(move |p| p.rect.y < area.bottom())
            .filter(move |p| p.rect.intersects(&area))
    }

    /// Converts a document position to a position on the closest page of the
    /// row at or above it.
    ///
    /// Returns `None` for an empty document.
    pub fn to_page(&self, p: Point) -> Option<PagePoint> {
        let row = self.row_at(p.y)?;
        let slot = match &self.pages[self.pages_of(row)] {
            // The middle of the gap between them is as close to one as to the other.
            [left, right] if p.x >= (left.rect.right() + right.rect.x) / 2.0 => right,
            pages => pages.first()?,
        };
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

    /// Moves `viewport` so it stays inside the document, and in a paged arrangement
    /// on the row that it shows.
    ///
    /// See [`clamp_to`](Self::clamp_to).
    pub fn clamp_viewport(&self, viewport: Rect) -> Rect {
        let row = self.arrangement.paged.then(|| self.row_in(viewport));
        self.clamp_to(viewport, row.flatten().map_or(0, |row| row.pages.start))
    }

    /// Moves `viewport` so it stays inside the [`room`](Self::room) of `page`.
    ///
    /// A viewport wider than the room is centered on it; one taller is
    /// aligned to its top. The origin is rounded to whole pixels.
    pub fn clamp_to(&self, viewport: Rect, page: u32) -> Rect {
        let room = self.room(page);
        let x = if viewport.width >= room.width {
            room.x + (room.width - viewport.width) / 2.0
        } else {
            viewport.x.clamp(room.x, room.right() - viewport.width)
        };
        let y = if viewport.height >= room.height {
            room.y
        } else {
            viewport.y.clamp(room.y, room.bottom() - viewport.height)
        };
        Rect {
            x: x.round(),
            y: y.round(),
            ..viewport
        }
    }
}

/// Returns the first of `count` rows for which `is_past` holds, or `count`; it has to hold
/// for all rows after that one.
fn first_row(count: u32, is_past: impl Fn(u32) -> bool) -> u32 {
    let (mut low, mut high) = (0, count);
    while low < high {
        let middle = low + (high - low) / 2;
        if is_past(middle) {
            high = middle;
        } else {
            low = middle + 1;
        }
    }
    low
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

    const PAIRS: Arrangement = Arrangement {
        pairs: true,
        cover: false,
        paged: false,
    };
    const BOOK: Arrangement = Arrangement {
        cover: true,
        ..PAIRS
    };

    fn arranged(sizes: &[Size], arrangement: Arrangement, view_height: f64) -> Layout {
        let spacing = Spacing {
            gap: 10.0,
            spine: 4.0,
            view_height,
        };
        Layout::arranged(sizes, 1.0, arrangement, spacing)
    }

    fn paged(arrangement: Arrangement) -> Arrangement {
        Arrangement {
            paged: true,
            ..arrangement
        }
    }

    fn rows(layout: &Layout) -> Vec<Range<u32>> {
        let mut rows: Vec<Range<u32>> = Vec::new();
        for page in 0..layout.pages().len() as u32 {
            let row = layout.row_of(page).unwrap().pages;
            assert!(row.contains(&page));
            if rows.last() != Some(&row) {
                rows.push(row);
            }
        }
        rows
    }

    #[test]
    fn pages_form_pairs_with_and_without_a_cover() {
        let rows = |count, arrangement| rows(&arranged(&vec![A4; count], arrangement, 0.0));
        assert_eq!(rows(4, PAIRS), [0..2, 2..4]);
        assert_eq!(rows(5, PAIRS), [0..2, 2..4, 4..5]);
        assert_eq!(rows(4, BOOK), [0..1, 1..3, 3..4]);
        assert_eq!(rows(5, BOOK), [0..1, 1..3, 3..5]);
        for arrangement in [PAIRS, BOOK] {
            for count in 1..9 {
                let layout = arranged(&vec![A4; count], arrangement, 0.0);
                for page in 0..count as u32 {
                    let row = layout.row_of(page).unwrap().pages;
                    assert_eq!(arrangement.row(page, count), row);
                }
            }
        }
    }

    #[test]
    fn pages_of_a_pair_begin_at_the_same_height() {
        let l = arranged(&[A4, WIDE, WIDE, WIDE], PAIRS, 0.0);
        let r: Vec<Rect> = l.pages().iter().map(|p| p.rect).collect();
        assert_eq!(l.width(), 842.0 * 2.0 + 4.0 + 20.0);
        // Each row is centered as a whole.
        assert_eq!(r[0].x, ((l.width() - 595.0 - 4.0 - 842.0) / 2.0).floor());
        assert_eq!((r[0].y, r[1].y), (10.0, 10.0));
        assert_eq!(r[1].x, r[0].right() + 4.0);
        assert_eq!((r[2].x, r[2].y), (10.0, 10.0 + 842.0 + 10.0));
        assert_eq!(l.height(), r[3].bottom() + 10.0);
    }

    #[test]
    fn a_page_without_a_partner_stays_on_its_side() {
        let l = arranged(&[A4; 4], BOOK, 0.0);
        let pages = l.pages();
        assert_eq!(pages[0].rect.x, pages[2].rect.x);
        assert_eq!(pages[3].rect.x, pages[1].rect.x);
        for page in 0..4 {
            let row = l.row_of(page).unwrap().rect;
            assert_eq!((row.x, row.width), (10.0, 595.0 * 2.0 + 4.0));
        }
        let only = arranged(&[A4], BOOK, 0.0);
        assert_eq!(only.width(), 595.0 + 20.0);
        assert!(!only.arrangement().pairs);
    }

    #[test]
    fn pages_in_works_for_pairs_of_different_heights() {
        let l = arranged(&[A4, WIDE, WIDE, A4, A4], PAIRS, 0.0);
        let found = |area| {
            let pages = l.pages_in(area).map(|p| p.index);
            pages.collect::<Vec<_>>()
        };
        // Below the second page, beside the first one.
        assert_eq!(found(Rect::new(0.0, 700.0, 2000.0, 50.0)), [0]);
        assert_eq!(found(Rect::new(0.0, 700.0, 2000.0, 900.0)), [0, 2, 3]);
        assert_eq!(found(Rect::new(0.0, 1600.0, 2000.0, 50.0)), [3]);
        assert_eq!(found(Rect::new(0.0, 1600.0, 2000.0, 500.0)), [3, 4]);
        assert_eq!(found(Rect::new(0.0, 1e6, 2000.0, 500.0)), []);
        // Only the right half.
        assert_eq!(found(Rect::new(1000.0, 0.0, 300.0, 3000.0)), [1, 3]);
    }

    #[test]
    fn positions_belong_to_the_closest_page_of_a_pair() {
        let l = arranged(&[A4, WIDE, A4, A4], PAIRS, 0.0);
        let (left, right) = (l.pages()[0].rect, l.pages()[1].rect);
        let page = |x, y| l.to_page(Point::new(x, y)).unwrap().page;
        assert_eq!(page(-500.0, 100.0), 0);
        assert_eq!(page(left.right() + 1.0, 100.0), 0);
        assert_eq!(page(right.x - 1.0, 100.0), 1);
        assert_eq!(page(right.right() + 500.0, 100.0), 1);
        // Below the shorter page, and in the gap between the rows.
        assert_eq!(page(right.x + 5.0, 800.0), 1);
        assert_eq!(page(right.x + 5.0, 857.0), 1);
        assert_eq!(page(right.x + 5.0, 863.0), 2);
        assert_eq!(page(l.pages()[3].rect.x, 863.0), 3);
        let p = Point::new(right.x + 30.0, 40.0);
        assert_eq!(l.from_page(l.to_page(p).unwrap()), Some(p));
    }

    #[test]
    fn a_paged_view_shows_one_row() {
        for view in [
            Rect::new(0.0, 0.0, 700.0, 1000.0),
            Rect::new(0.0, 0.0, 700.0, 500.0),
        ] {
            for arrangement in [Arrangement::default(), PAIRS, BOOK].map(paged) {
                let l = arranged(&[A4, WIDE, A4, A4, WIDE], arrangement, view.height);
                let mut end = 0.0;
                for row in rows(&l) {
                    let room = l.room(row.start);
                    assert_eq!(room.y, end);
                    end = room.bottom();
                    // From one end to the other.
                    for y in [f64::MIN / 2.0, room.y, room.y + 77.0, f64::MAX / 2.0] {
                        let v = l.clamp_to(Rect { y, ..view }, row.start);
                        assert!(v.y >= room.y && v.bottom() <= room.bottom());
                        let mut seen = l.pages_in(Rect {
                            x: -1e5,
                            width: 2e5,
                            ..v
                        });
                        assert!(seen.all(|p| row.contains(&p.index)));
                        assert_eq!(l.row_in(v).unwrap().pages, row);
                        assert_eq!(l.clamp_viewport(v), v);
                    }
                }
                assert_eq!(end, l.height());
            }
        }
    }

    #[test]
    fn a_paged_row_that_fits_is_centered() {
        let l = arranged(&[A4, WIDE], paged(Arrangement::default()), 1001.0);
        for page in l.pages() {
            let room = l.room(page.index);
            assert_eq!(room.height, 1001.0);
            assert_eq!(
                page.rect.y - room.y,
                ((1001.0 - page.rect.height) / 2.0).floor()
            );
            // Above it is still its own.
            let above = Point::new(room.center().x, room.y);
            assert_eq!(l.to_page(above).unwrap().page, page.index);
        }
    }
}
