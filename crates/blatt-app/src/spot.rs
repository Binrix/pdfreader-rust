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
    /// Never on a later page than `page`. A corner in the gap above a page has a negative `y`.
    pub corner: Option<PagePoint>,
}

impl Spot {
    /// Describes a view of a document in which `page` is the current one.
    pub fn of(layout: &Layout, viewport: Rect, page: u32) -> Self {
        let start = Self { page, corner: None };
        if start.viewport(layout, viewport) == Some(viewport) {
            return start;
        }
        let corner = layout
            .to_page(Point::new(viewport.x, viewport.y))
            .map(|corner| below_gap(layout, viewport, corner));
        Self {
            page,
            corner: corner.filter(|corner| corner.page <= page),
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

    /// Returns the viewport that shows this spot, of the same size as `viewport`.
    ///
    /// Returns `None` if the document has no such page.
    pub fn viewport(self, layout: &Layout, viewport: Rect) -> Option<Rect> {
        let page = self.corner.map_or(self.page, |corner| corner.page);
        let slot = layout.page(page)?;
        let start = scroll::page_origin(layout, viewport, page)?;
        let to = self.corner.map_or(start, |corner| {
            let gap = slot.rect.y - start.y;
            // The page can have shrunk since, and the gap is the same at every zoom.
            let down = (corner.y * slot.scale_y).clamp(-gap, slot.rect.height);
            let across = (corner.x * slot.scale_x).clamp(-gap, slot.rect.width);
            let fits = slot.rect.width + 2.0 * gap <= viewport.width;
            Point::new(
                if fits { start.x } else { slot.rect.x + across },
                slot.rect.y + down,
            )
        });
        Some(layout.clamp_viewport(Rect {
            x: to.x,
            y: to.y,
            ..viewport
        }))
    }
}

/// Expresses a place in the gap below a page relative to the next one, which it belongs to.
fn below_gap(layout: &Layout, viewport: Rect, place: PagePoint) -> PagePoint {
    let next = place.page + 1;
    match (layout.page(place.page), layout.page(next)) {
        (Some(slot), Some(below)) if viewport.y >= slot.rect.bottom() => PagePoint {
            page: next,
            x: (viewport.x - below.rect.x) / below.scale_x,
            y: (viewport.y - below.rect.y) / below.scale_y,
        },
        _ => place,
    }
}

#[cfg(test)]
mod tests {
    use blatt_render::Size;

    use super::*;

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
}
