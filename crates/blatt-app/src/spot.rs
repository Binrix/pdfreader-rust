//! Where in a document somebody is reading, to come back to it another day.

use blatt_view::{Layout, PagePoint, Point, Rect};

use crate::scroll;

/// A place in a document that does not depend on zoom and window.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Spot {
    /// The page the user is on, which need not be the uppermost one in view.
    pub page: u32,
    /// What is in the top left corner of the view, or `None` if that is where a jump to
    /// `page` leads.
    ///
    /// Never on a later page than `page`. A corner in the gap above a page has a negative `y`,
    /// one on the left page of a pair can be relative to the right one and have a negative `x`.
    pub corner: Option<PagePoint>,
}

impl Spot {
    /// Describes a view of a document in which `page` is the current one.
    pub fn of(layout: &Layout, viewport: Rect, page: u32) -> Self {
        let start = Self { page, corner: None };
        if start.viewport(layout, viewport) == Some(viewport) {
            return start;
        }
        Self {
            page,
            corner: corner(layout, viewport, page).filter(|corner| corner.page <= page),
        }
    }

    /// Returns the closest spot in a document that has only this many pages.
    pub fn within(self, pages: usize) -> Self {
        let last = pages.saturating_sub(1) as u32;
        if self.page > last {
            return Self {
                page: last,
                corner: None,
            };
        }
        self
    }

    /// Returns the same spot in a document where the pages have other places, which `place`
    /// returns, or `None` if its page is not there.
    ///
    /// If the pages in view are not the same any more, it is the start of the page.
    pub fn rearranged(self, place: impl Fn(u32) -> Option<u32>) -> Option<Self> {
        let page = place(self.page)?;
        let is_same = |corner: &PagePoint| {
            (corner.page..self.page).all(|above| {
                let distance = self.page - above;
                place(above).is_some_and(|above| above + distance == page)
            })
        };
        let corner = self.corner.filter(is_same).map(|corner| PagePoint {
            page: page - (self.page - corner.page),
            ..corner
        });
        Some(Self { page, corner })
    }

    /// Returns the viewport that shows this spot, of the same size as `viewport`.
    ///
    /// Pages that fit into its width are centered. Returns `None` if the document has no such
    /// page.
    pub fn viewport(self, layout: &Layout, viewport: Rect) -> Option<Rect> {
        let found = self.find(layout, viewport, true)?;
        // The page beside the one in the corner can be higher and push everything down.
        if layout.arrangement().pairs {
            return Some(scroll::with_page(layout, found, self.page));
        }
        Some(found)
    }

    /// Returns the viewport that shows this spot exactly as it was, if the zoom is the same.
    pub fn same_viewport(self, layout: &Layout, viewport: Rect) -> Option<Rect> {
        self.find(layout, viewport, false)
    }

    fn find(self, layout: &Layout, viewport: Rect, centers: bool) -> Option<Rect> {
        let start = scroll::page_origin(layout, viewport, self.page)?;
        let to = match self.corner {
            None => start,
            Some(corner) => {
                let row = layout.row_of(corner.page)?;
                if corner.page != self.page && row.pages.contains(&self.page) {
                    // They were on top of each other and are side by side now. The page the
                    // user is on begins at the same height of the view as before.
                    let above = below_corner(layout, corner)?;
                    let slot = layout.page(self.page)?;
                    Point::new(start.x, slot.rect.y - above)
                } else {
                    place(layout, viewport, corner, centers)?
                }
            }
        };
        let moved = Rect {
            x: to.x,
            y: to.y,
            ..viewport
        };
        Some(layout.clamp_to(moved, self.page))
    }
}

/// Returns the upper left corner of a view, on the page that is closest to `page` among those
/// in the uppermost row in view.
///
/// Whatever the arrangement, the page after that one is then the first of the next row.
fn corner(layout: &Layout, viewport: Rect, page: u32) -> Option<PagePoint> {
    let above = layout.to_page(Point::new(viewport.x, viewport.y))?;
    let mut row = layout.row_of(above.page)?;
    if viewport.y >= row.rect.bottom() {
        // The gap below a row belongs to the next one.
        row = layout.row_of(row.pages.end).unwrap_or(row);
    }
    let slot = layout.page(page.clamp(row.pages.start, row.pages.end - 1))?;
    Some(PagePoint {
        page: slot.index,
        x: (viewport.x - slot.rect.x) / slot.scale_x,
        y: (viewport.y - slot.rect.y) / slot.scale_y,
    })
}

/// Returns the height from a corner down to where the next page began, below that of the corner.
fn below_corner(layout: &Layout, corner: PagePoint) -> Option<f64> {
    let slot = layout.page(corner.page)?;
    Some(slot.rect.height - corner.y * slot.scale_y + layout.spacing().gap)
}

/// Returns the origin of a view with `corner` in its upper left corner.
fn place(layout: &Layout, viewport: Rect, corner: PagePoint, centers: bool) -> Option<Point> {
    let slot = layout.page(corner.page)?;
    if !centers {
        return layout.from_page(corner);
    }
    let row = layout.row_of(corner.page)?.rect;
    let gap = layout.spacing().gap;
    // The page can have shrunk since, and the gap is the same at every zoom.
    let down = (corner.y * slot.scale_y).clamp(-gap, row.height);
    let left = row.x - slot.rect.x - gap;
    let across = (corner.x * slot.scale_x).clamp(left, slot.rect.width);
    let fits = row.width + 2.0 * gap <= viewport.width;
    let x = if fits {
        scroll::page_origin(layout, viewport, corner.page)?.x
    } else {
        slot.rect.x + across
    };
    Some(Point::new(x, slot.rect.y + down))
}

#[cfg(test)]
mod tests {
    use blatt_render::Size;
    use blatt_view::{Arrangement, Spacing};

    use super::*;
    use crate::scroll::Scroller;

    const GAP: f64 = 16.0;

    /// Twelve hundred pages, portrait and landscape in turn, with an odd one in between.
    fn layout(scale: f32) -> Layout {
        let size = |width, height| Size { width, height };
        let sizes: Vec<Size> = (0..1200)
            .map(|page| match page % 5 {
                1 => size(842.0, 595.0),
                3 => size(297.64, 419.53),
                _ => size(595.276, 841.89),
            })
            .collect();
        Layout::new(&sizes, scale, GAP)
    }

    fn view(width: f64, height: f64) -> Rect {
        Rect::new(0.0, 0.0, width, height)
    }

    fn near(a: f64, b: f64) -> bool {
        (a - b).abs() <= 1.0
    }

    #[test]
    fn the_same_window_shows_exactly_the_same() {
        for scale in [0.4, 1.0, 1.6666667, 5.3] {
            let layout = layout(scale);
            let end = layout.height();
            for step in 0..500 {
                let wanted = Rect::new(0.0, end * f64::from(step) / 499.0, 900.0, 700.0);
                let viewport = layout.clamp_viewport(Rect {
                    x: (layout.width() - 900.0) / 2.0,
                    ..wanted
                });
                let page = layout
                    .to_page(Point::new(0.0, viewport.bottom()))
                    .unwrap()
                    .page;
                let again = Spot::of(&layout, viewport, page).viewport(&layout, viewport);
                assert!(near(again.unwrap().y, viewport.y), "{scale}: {viewport:?}");
            }
        }
    }

    #[test]
    fn another_zoom_and_window_show_the_same_line_at_the_top() {
        let (small, large) = (layout(1.0), layout(2.7));
        let corner = PagePoint {
            page: 745,
            x: 0.0,
            y: 300.0,
        };
        let top = small.from_page(corner).unwrap();
        let viewport = small.clamp_viewport(Rect::new(0.0, top.y, 1000.0, 600.0));
        let spot = Spot::of(&small, viewport, 745);
        let again = spot.viewport(&large, view(700.0, 1200.0)).unwrap();
        let place = large.to_page(Point::new(again.x, again.y)).unwrap();
        assert_eq!(place.page, 745);
        assert!(near(place.y, 300.0), "{place:?}");
        // The page is now wider than the view and begins at its left edge.
        assert_eq!(again.x, large.page(745).unwrap().rect.x - GAP);
    }

    #[test]
    fn the_start_of_a_page_stays_its_start() {
        let (small, large) = (layout(1.0), layout(2.7));
        let viewport = Spot {
            page: 30,
            corner: None,
        }
        .viewport(&small, view(1000.0, 600.0))
        .unwrap();
        let spot = Spot::of(&small, viewport, 30);
        assert_eq!(spot.corner, None);
        let again = spot.viewport(&large, view(1000.0, 600.0)).unwrap();
        assert_eq!(again.y, large.page(30).unwrap().rect.y - GAP);
    }

    #[test]
    fn a_corner_between_two_pages_belongs_to_the_lower_one() {
        let layout = layout(1.0);
        let top = layout.page(8).unwrap().rect.y;
        let viewport = layout.clamp_viewport(Rect::new(0.0, top - 5.0, 1000.0, 600.0));
        let spot = Spot::of(&layout, viewport, 8);
        assert_eq!(spot.corner.unwrap().page, 8);
        assert_eq!(spot.viewport(&layout, viewport), Some(viewport));
    }

    #[test]
    fn the_part_of_a_large_page_is_found_again() {
        let layout = layout(4.0);
        let slot = layout.page(2).unwrap().rect;
        let viewport = Rect::new(slot.x + 1200.0, slot.y + 900.0, 800.0, 600.0);
        let spot = Spot::of(&layout, viewport, 2);
        assert_eq!(spot.viewport(&layout, viewport), Some(viewport));
    }

    #[test]
    fn a_shorter_document_ends_on_its_last_page() {
        let spot = Spot {
            page: 700,
            corner: Some(PagePoint {
                page: 699,
                x: 0.0,
                y: 400.0,
            }),
        };
        assert_eq!(spot.within(1200), spot);
        let last = Spot {
            page: 41,
            corner: None,
        };
        assert_eq!(spot.within(42), last);
        assert_eq!(spot.within(700).page, 699);
        // Without a page there is nowhere to go, but nothing breaks.
        let empty = Layout::new(&[], 1.0, GAP);
        assert_eq!(spot.within(0).viewport(&empty, view(100.0, 100.0)), None);
    }

    #[test]
    fn a_page_that_has_shrunk_stays_in_view() {
        let layout = Layout::new(
            &[Size {
                width: 300.0,
                height: 200.0,
            }; 9],
            1.0,
            GAP,
        );
        let spot = Spot {
            page: 4,
            corner: Some(PagePoint {
                page: 4,
                x: 5000.0,
                y: 5000.0,
            }),
        };
        let viewport = spot.viewport(&layout, view(250.0, 150.0)).unwrap();
        assert_eq!(viewport.y, layout.page(4).unwrap().rect.bottom());
        assert!(viewport.right() <= layout.width());
    }

    const PAIRS: Arrangement = Arrangement {
        pairs: true,
        cover: false,
        paged: false,
    };

    /// Every arrangement there is.
    fn arrangements() -> impl Iterator<Item = Arrangement> {
        (0..8).map(|n| Arrangement {
            pairs: n & 1 != 0,
            cover: n & 2 != 0,
            paged: n & 4 != 0,
        })
    }

    fn arranged(pages: usize, scale: f32, arrangement: Arrangement, height: f64) -> Layout {
        let sizes: Vec<Size> = layout(1.0).pages()[..pages]
            .iter()
            .map(|p| p.size)
            .collect();
        let spacing = Spacing {
            gap: GAP,
            spine: 4.0,
            view_height: height,
        };
        Layout::arranged(&sizes, scale, arrangement, spacing)
    }

    #[test]
    fn every_arrangement_finds_its_own_spots_again() {
        for arrangement in arrangements() {
            for (scale, width) in [(0.5, 900.0), (1.0, 900.0), (3.0, 700.0)] {
                let layout = arranged(30, scale, arrangement, 600.0);
                let scroller = Scroller::default();
                for step in 0..300 {
                    let share = f64::from(step) / 299.0;
                    let x = layout.width() * (share * 7.0).fract();
                    let wanted = Rect::new(x, layout.height() * share, width, 600.0);
                    let viewport = layout.clamp_viewport(wanted);
                    let page = scroller.current_page(&layout, viewport).unwrap();
                    let spot = Spot::of(&layout, viewport, page);
                    let same = spot.same_viewport(&layout, viewport).unwrap();
                    assert!(near(same.x, viewport.x) && near(same.y, viewport.y));
                    let again = spot.viewport(&layout, viewport).unwrap();
                    assert!(near(again.y, viewport.y), "{arrangement:?}: {spot:?}");
                }
            }
        }
    }

    #[test]
    fn spots_lead_to_the_same_page_in_every_other_arrangement() {
        for from in arrangements() {
            let before = arranged(41, 1.0, from, 600.0);
            for to in arrangements() {
                let after = arranged(41, 0.7, to, 500.0);
                for step in 0..100 {
                    let y = before.height() * f64::from(step) / 199.0;
                    let viewport = before.clamp_viewport(Rect::new(0.0, y, 900.0, 600.0));
                    let page = Scroller::default().current_page(&before, viewport).unwrap();
                    let spot = Spot::of(&before, viewport, page);
                    let now = spot.viewport(&after, view(900.0, 500.0)).unwrap();
                    let now = scroll::with_page(&after, now, page);
                    let area = after.page(page).unwrap().rect;
                    // The gap above a page belongs to it.
                    let is_seen = area.inflate(0.0, GAP).intersects(&now);
                    assert!(is_seen, "{from:?} {to:?} {spot:?} {now:?}");
                }
            }
        }
    }

    #[test]
    fn the_line_at_the_top_stays_there_when_pages_become_pairs() {
        let single = arranged(20, 1.0, Arrangement::default(), 600.0);
        let pairs = arranged(20, 1.0, PAIRS, 600.0);
        for page in [10, 7] {
            let line = PagePoint {
                page,
                x: 0.0,
                y: 300.0,
            };
            let y = single.from_page(line).unwrap().y;
            let viewport = single.clamp_viewport(Rect::new(0.0, y, 1300.0, 500.0));
            let now = Spot::of(&single, viewport, page).viewport(&pairs, viewport);
            let there = pairs.from_page(line).unwrap().y;
            assert!(near(now.unwrap().y, there));
        }
    }

    #[test]
    fn a_page_that_moves_beside_the_one_above_keeps_its_height() {
        let single = arranged(20, 1.0, Arrangement::default(), 600.0);
        let pairs = arranged(20, 1.0, PAIRS, 600.0);
        // Page 5 begins in the middle of the view, below page 4.
        let top = |layout: &Layout| layout.page(5).unwrap().rect.y;
        let viewport = single.clamp_viewport(Rect::new(0.0, top(&single) - 200.0, 1300.0, 500.0));
        let now = Spot::of(&single, viewport, 5).viewport(&pairs, viewport);
        assert_eq!(now.unwrap().y, top(&pairs) - 200.0);
    }

    #[test]
    fn a_spot_goes_along_with_its_pages() {
        let spot = |page, corner: Option<u32>| Spot {
            page,
            corner: corner.map(|page| PagePoint {
                page,
                x: 1.0,
                y: 2.0,
            }),
        };
        let two_before = |page: u32| page.checked_sub(2);
        assert_eq!(
            spot(5, Some(4)).rearranged(two_before),
            Some(spot(3, Some(2)))
        );
        assert_eq!(spot(5, None).rearranged(two_before), Some(spot(3, None)));
        assert_eq!(spot(1, Some(0)).rearranged(two_before), None);
        // The page above it is another one.
        assert_eq!(spot(2, Some(1)).rearranged(two_before), Some(spot(0, None)));
        let without_4 = |page| match page {
            4 => None,
            5.. => Some(page - 1),
            _ => Some(page),
        };
        assert_eq!(spot(6, Some(3)).rearranged(without_4), Some(spot(5, None)));
        assert_eq!(
            spot(6, Some(5)).rearranged(without_4),
            Some(spot(5, Some(4)))
        );
        assert_eq!(
            spot(6, Some(6)).rearranged(without_4),
            Some(spot(5, Some(5)))
        );
    }
}
