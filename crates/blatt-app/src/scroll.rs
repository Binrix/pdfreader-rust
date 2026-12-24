//! Scrolling: limits, easing, page jumps and scroll bars.
//!
//! All positions are device pixels in the document space of
//! [`blatt_view::Layout`].

use std::time::Duration;

use blatt_view::{Layout, PagePoint, Point, Rect};

use crate::spot::Spot;

/// Part of the view above a match that had to be scrolled to.
const ABOVE_MATCH: f64 = 0.3;
/// Part of the view at each edge where a match does not count as visible.
const EDGE: f64 = 0.12;
/// Time constant of the easing: after this time, 63 % of the way are done.
const EASING: f64 = 0.045;

/// Moves the viewport over the document.
#[derive(Debug, Default)]
pub struct Scroller {
    /// Exact position while easing; the viewport itself sits on whole pixels.
    position: Point,
    target: Option<Point>,
    /// Place last jumped to, until the user scrolls.
    pinned: Option<PagePoint>,
}

impl Scroller {
    /// Returns `true` while the viewport is on its way to a target.
    pub fn is_active(&self) -> bool {
        self.target.is_some()
    }

    /// Ends any movement, for example because the zoom changed.
    pub fn stop(&mut self) {
        self.target = None;
    }

    /// Scrolls by a distance, continuing from the target of a movement under way.
    ///
    /// With `smooth`, [`advance`](Self::advance) moves the viewport there;
    /// otherwise the new viewport is returned right away.
    pub fn scroll_by(
        &mut self,
        layout: &Layout,
        viewport: Rect,
        dx: f64,
        dy: f64,
        smooth: bool,
    ) -> Option<Rect> {
        let from = self.target.unwrap_or(Point::new(viewport.x, viewport.y));
        let to = Point::new(from.x + dx, from.y + dy);
        self.scroll_to(layout, viewport, to, smooth)
    }

    /// Scrolls to a position; see [`scroll_by`](Self::scroll_by) for `smooth`.
    pub fn scroll_to(
        &mut self,
        layout: &Layout,
        viewport: Rect,
        to: Point,
        smooth: bool,
    ) -> Option<Rect> {
        self.pinned = None;
        let goal = layout.clamp_viewport(Rect {
            x: to.x,
            y: to.y,
            ..viewport
        });
        if (goal.x, goal.y) == (viewport.x, viewport.y) {
            self.target = None;
            return None;
        }
        if !smooth {
            self.target = None;
            return Some(goal);
        }
        if self.target.is_none() {
            self.position = Point::new(viewport.x, viewport.y);
        }
        self.target = Some(Point::new(goal.x, goal.y));
        None
    }

    /// Jumps to the top of a page.
    pub fn go_to_page(&mut self, layout: &Layout, viewport: Rect, page: u32) -> Option<Rect> {
        self.go_to_place(layout, viewport, page, None)
    }

    /// Jumps to a point on a page, given in points from its top left corner.
    ///
    /// Without a point, or if the page fits into the width of the view, the
    /// page is placed as by [`go_to_page`](Self::go_to_page).
    pub fn go_to_place(
        &mut self,
        layout: &Layout,
        viewport: Rect,
        page: u32,
        at: Option<(f32, f32)>,
    ) -> Option<Rect> {
        let origin = page_origin(layout, viewport, page)?;
        let slot = layout.page(page)?;
        let (x, y) = at.map_or((0.0, 0.0), |(x, y)| (f64::from(x), f64::from(y)));
        // Destinations can lie outside the page; its edges are as close as it gets.
        let across = (x * slot.scale_x).clamp(0.0, slot.rect.width);
        let down = (y * slot.scale_y).clamp(0.0, slot.rect.height);
        let to = Point::new(
            if slot.rect.width > viewport.width {
                origin.x + across
            } else {
                origin.x
            },
            origin.y + down,
        );
        let moved = self.scroll_to(layout, viewport, to, false);
        self.pinned = Some(PagePoint {
            page,
            x,
            y: y + viewport.height * ABOVE_MATCH / slot.scale_y,
        });
        moved
    }

    /// Makes an area of a page visible, given in points from its top left corner.
    ///
    /// Nothing moves if the area is visible already and not close to an edge.
    pub fn reveal(
        &mut self,
        layout: &Layout,
        viewport: Rect,
        page: u32,
        area: Rect,
    ) -> Option<Rect> {
        let corner = |x, y| layout.from_page(PagePoint { page, x, y });
        let (start, end) = (
            corner(area.x, area.y)?,
            corner(area.right(), area.bottom())?,
        );
        let visible = |from: f64, to: f64, view: f64, size: f64| {
            from >= view + size * EDGE && to <= view + size * (1.0 - EDGE)
        };
        let y = if visible(start.y, end.y, viewport.y, viewport.height) {
            viewport.y
        } else {
            start.y - viewport.height * ABOVE_MATCH
        };
        let x = if visible(start.x, end.x, viewport.x, viewport.width) {
            viewport.x
        } else {
            // The usual place of the page, unless that hides the area.
            let usual = page_origin(layout, viewport, page)?.x;
            if visible(start.x, end.x, usual, viewport.width) {
                usual
            } else {
                // Centered; an area wider than the view shows its start.
                ((start.x + end.x - viewport.width) / 2.0).min(start.x - viewport.width * EDGE)
            }
        };
        let moved = self.scroll_to(layout, viewport, Point::new(x, y), false);
        self.pinned = Some(PagePoint {
            page,
            x: area.x,
            y: area.bottom(),
        });
        moved
    }

    /// Goes to where somebody has stopped reading.
    pub fn resume(&mut self, layout: &Layout, viewport: Rect, spot: Spot) -> Option<Rect> {
        let goal = spot.viewport(layout, viewport)?;
        self.target = None;
        self.pinned = None;
        // Another window can show more or less of the pages below, or the user had jumped there.
        if self.current_page(layout, goal) != Some(spot.page) {
            let slot = layout.page(spot.page)?;
            let place = goal.y + goal.height * ABOVE_MATCH - slot.rect.y;
            self.pinned = Some(PagePoint {
                page: spot.page,
                x: 0.0,
                y: (place / slot.scale_y).max(0.0),
            });
        }
        (goal != viewport).then_some(goal)
    }

    /// Returns where the user is, to [`resume`](Self::resume) there later.
    pub fn spot(&self, layout: &Layout, viewport: Rect) -> Option<Spot> {
        let page = self.current_page(layout, viewport)?;
        Some(Spot::of(layout, viewport, page))
    }

    /// Returns `true` from a jump until the user scrolls.
    pub fn is_pinned(&self) -> bool {
        self.pinned.is_some()
    }

    /// Moves towards the target by the time `elapsed` since the last call.
    ///
    /// Returns the new viewport, or `None` if nothing is moving.
    pub fn advance(&mut self, viewport: Rect, elapsed: Duration) -> Option<Rect> {
        let target = self.target?;
        let share = eased(elapsed);
        let step = |from: f64, to: f64| from + (to - from) * share;
        self.position = Point::new(
            step(self.position.x, target.x),
            step(self.position.y, target.y),
        );
        let left = (target.x - self.position.x).hypot(target.y - self.position.y);
        if left < 0.5 {
            self.position = target;
            self.target = None;
        }
        Some(Rect {
            x: self.position.x.round(),
            y: self.position.y.round(),
            ..viewport
        })
    }

    /// Returns the page the user is on.
    ///
    /// The probe line wanders from the top of the viewport to its bottom as
    /// the document scrolls past, so the first and the last page are reached
    /// even when several pages fit into the view. A page jumped to counts
    /// until the next scroll, wherever the end of the document stopped it.
    pub fn current_page(&self, layout: &Layout, viewport: Rect) -> Option<u32> {
        let pages = layout.pages();
        let last = pages.len().checked_sub(1)?;
        if let Some(place) = self.pinned.filter(|p| p.page as usize <= last) {
            return Some(place.page);
        }
        let probe = probe(layout, viewport);
        // The gap above a page belongs to it: that is where a jump ends up.
        let index = pages.partition_point(|p| p.rect.bottom() <= probe);
        Some(index.min(last) as u32)
    }

    /// Returns the place in the document the user is at, on the current page.
    pub fn current_place(&self, layout: &Layout, viewport: Rect) -> Option<PagePoint> {
        let page = self.current_page(layout, viewport)?;
        if let Some(place) = self.pinned.filter(|p| p.page == page) {
            return Some(place);
        }
        let slot = layout.page(page)?;
        Some(PagePoint {
            page,
            x: 0.0,
            y: (probe(layout, viewport) - slot.rect.y) / slot.scale_y,
        })
    }
}

/// Returns the height in the document that decides where the user is.
fn probe(layout: &Layout, viewport: Rect) -> f64 {
    let progress = fraction(viewport.y, layout.height() - viewport.height);
    viewport.y + viewport.height * progress
}

/// Returns the share of a movement that is done after `elapsed`.
pub fn eased(elapsed: Duration) -> f64 {
    1.0 - (-elapsed.as_secs_f64() / EASING).exp()
}

/// Returns the viewport origin that shows the top of `page`, centered if it fits.
pub fn page_origin(layout: &Layout, viewport: Rect, page: u32) -> Option<Point> {
    let rect = layout.page(page)?.rect;
    // The layout leaves the same gap above the first page as between pages.
    let gap = layout.pages().first().map_or(0.0, |p| p.rect.y);
    let x = if rect.width + 2.0 * gap > viewport.width {
        rect.x - gap
    } else {
        rect.center().x - viewport.width / 2.0
    };
    Some(Point::new(x, rect.y - gap))
}

/// Returns `true` if `page` including the gap around it fits into the viewport's height.
pub fn page_fits(layout: &Layout, viewport: Rect, page: u32) -> bool {
    let gap = layout.pages().first().map_or(0.0, |p| p.rect.y);
    layout
        .page(page)
        .is_some_and(|p| p.rect.height + 2.0 * gap <= viewport.height)
}

/// One scroll bar: where the visible part starts and how large it is, both 0 to 1.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Bar {
    /// 0 at the start of the document, 1 at the end.
    pub position: f32,
    /// 1 if there is nothing to scroll.
    pub size: f32,
}

impl Bar {
    /// Describes a view of `visible` pixels at `offset` in a document of `total` pixels.
    pub fn new(offset: f64, visible: f64, total: f64) -> Self {
        Self {
            position: fraction(offset, total - visible) as f32,
            size: if total > visible && total > 0.0 {
                (visible / total) as f32
            } else {
                1.0
            },
        }
    }

    /// Returns the offset for a bar position, the inverse of [`new`](Self::new).
    pub fn offset(position: f32, visible: f64, total: f64) -> f64 {
        f64::from(position.clamp(0.0, 1.0)) * (total - visible).max(0.0)
    }
}

fn fraction(value: f64, max: f64) -> f64 {
    if max > 0.0 {
        (value / max).clamp(0.0, 1.0)
    } else {
        0.0
    }
}

#[cfg(test)]
mod tests {
    use blatt_render::Size;

    use super::*;

    const PAGE: Size = Size {
        width: 100.0,
        height: 200.0,
    };
    const FRAME: Duration = Duration::from_millis(8);

    /// Pages at y = 10..210, 220..420, 430..630, ...
    fn layout(pages: usize) -> Layout {
        Layout::new(&vec![PAGE; pages], 1.0, 10.0)
    }

    fn at(y: f64) -> Rect {
        Rect::new(-40.0, y, 200.0, 150.0)
    }

    #[test]
    fn jumps_stop_at_the_ends_of_the_document() {
        let l = layout(3);
        let mut s = Scroller::default();
        let down = s.scroll_by(&l, at(0.0), 0.0, 1e9, false).unwrap();
        assert_eq!(down.bottom(), l.height());
        assert_eq!(s.scroll_by(&l, down, 0.0, 50.0, false), None);
        let up = s.scroll_by(&l, down, 0.0, -1e9, false).unwrap();
        assert_eq!(up.y, 0.0);
    }

    #[test]
    fn easing_arrives_exactly_and_never_turns_back() {
        let l = layout(5);
        let mut s = Scroller::default();
        assert_eq!(s.scroll_by(&l, at(0.0), 0.0, 100.0, true), None);
        let mut v = at(0.0);
        let mut frames = 0;
        while let Some(next) = s.advance(v, FRAME) {
            assert!(next.y >= v.y && next.y.fract() == 0.0);
            v = next;
            frames += 1;
        }
        assert_eq!(v.y, 100.0);
        // Fast enough not to feel like lag: about 250 ms at 120 Hz.
        assert!((5..=32).contains(&frames), "{frames} frames");
    }

    #[test]
    fn notches_during_a_movement_add_up() {
        let l = layout(5);
        let mut s = Scroller::default();
        s.scroll_by(&l, at(0.0), 0.0, 100.0, true);
        let mut v = s.advance(at(0.0), FRAME).unwrap();
        s.scroll_by(&l, v, 0.0, 100.0, true);
        while let Some(next) = s.advance(v, FRAME) {
            v = next;
        }
        assert_eq!(v.y, 200.0);
    }

    #[test]
    fn a_long_pause_still_ends_at_the_target() {
        let l = layout(5);
        let mut s = Scroller::default();
        s.scroll_by(&l, at(0.0), 0.0, 100.0, true);
        let v = s.advance(at(0.0), Duration::from_secs(3)).unwrap();
        assert_eq!(v.y, 100.0);
        assert!(!s.is_active());
    }

    #[test]
    fn a_page_jump_shows_the_top_of_the_page() {
        let l = layout(5);
        let mut s = Scroller::default();
        let v = s.go_to_page(&l, at(0.0), 2).unwrap();
        assert_eq!(v.y, 420.0);
        assert_eq!(s.current_page(&l, v), Some(2));
        assert_eq!(s.go_to_page(&l, v, 9), None);
    }

    #[test]
    fn every_page_can_be_the_current_one() {
        let l = layout(6);
        let s = Scroller::default();
        // Four pages fit into this view at once.
        let tall = |y| Rect::new(0.0, y, 200.0, 850.0);
        let end = l.height() - 850.0;
        let mut seen: Vec<u32> = (0..=end as u32)
            .filter_map(|y| s.current_page(&l, tall(f64::from(y))))
            .collect();
        seen.dedup();
        assert_eq!(seen, [0, 1, 2, 3, 4, 5]);
    }

    #[test]
    fn a_page_jumped_to_counts_until_the_next_scroll() {
        let l = layout(6);
        let tall = Rect::new(0.0, 0.0, 200.0, 850.0);
        let mut s = Scroller::default();
        let v = s.go_to_page(&l, tall, 3).unwrap();
        assert_eq!(v.bottom(), l.height());
        assert_eq!(s.current_page(&l, v), Some(3));
        // Already at the end, so nothing moves, but the user did scroll.
        assert_eq!(s.scroll_by(&l, v, 0.0, 10.0, false), None);
        assert_eq!(s.current_page(&l, v), Some(5));
    }

    #[test]
    fn a_jump_to_a_place_puts_it_at_the_top() {
        let l = layout(5);
        let mut s = Scroller::default();
        let v = s.go_to_place(&l, at(0.0), 1, Some((50.0, 80.0))).unwrap();
        // Page 1 starts at 220; the gap of 10 stays above the place.
        assert_eq!((v.x, v.y), (-40.0, 290.0));
        assert_eq!(s.current_place(&l, v).unwrap().page, 1);
        let far = s.go_to_place(&l, v, 1, Some((0.0, 1e9))).unwrap();
        assert_eq!(far.y, 410.0, "not past the page");
    }

    #[test]
    fn a_place_on_a_wide_page_moves_sideways() {
        let l = Layout::new(&[PAGE; 2], 5.0, 10.0);
        let mut s = Scroller::default();
        let view = Rect::new(0.0, 0.0, 200.0, 150.0);
        let v = s.go_to_place(&l, view, 1, Some((30.0, 0.0))).unwrap();
        assert_eq!((v.x, v.y), (150.0, 1010.0));
    }

    #[test]
    fn a_visible_match_stays_where_it_is() {
        let l = layout(5);
        let mut s = Scroller::default();
        let area = |y| Rect::new(20.0, y, 30.0, 10.0);
        assert_eq!(s.reveal(&l, at(0.0), 0, area(60.0)), None);
        assert!(s.is_pinned());
        // Right at the lower edge of the view.
        let v = s.reveal(&l, at(0.0), 0, area(130.0)).unwrap();
        assert_eq!(v.y, 140.0 - 45.0);
        assert_eq!(v.x, -40.0);
    }

    #[test]
    fn a_match_beside_the_view_is_brought_in() {
        let l = Layout::new(&[PAGE; 2], 5.0, 10.0);
        let mut s = Scroller::default();
        let view = Rect::new(0.0, 0.0, 200.0, 150.0);
        for x in [0.0, 5.0, 45.0, 90.0] {
            let v = s
                .reveal(&l, view, 0, Rect::new(x, 100.0, 10.0, 4.0))
                .unwrap();
            let left = 10.0 + 5.0 * x;
            assert!(v.x <= left && v.right() >= left + 50.0, "{x}: {v:?}");
        }
        // Wider than the view: its start counts.
        let v = s.reveal(&l, view, 0, Rect::new(20.0, 100.0, 60.0, 4.0));
        assert_eq!(v.unwrap().x, 110.0 - 24.0);
    }

    #[test]
    fn a_match_is_on_the_current_page() {
        let l = layout(6);
        let mut s = Scroller::default();
        let v = s
            .reveal(&l, at(0.0), 3, Rect::new(0.0, 5.0, 10.0, 10.0))
            .unwrap();
        assert_eq!(s.current_page(&l, v), Some(3));
        assert_eq!(s.current_place(&l, v).unwrap().y, 15.0);
        s.scroll_by(&l, v, 0.0, 1.0, false);
        assert!(!s.is_pinned());
    }

    #[test]
    fn jumped_pages_are_current_without_the_pin() {
        let l = layout(200);
        let s = Scroller::default();
        for page in 0..199 {
            let to = page_origin(&l, at(0.0), page).unwrap();
            let v = l.clamp_viewport(at(to.y));
            assert_eq!(s.current_page(&l, v), Some(page));
        }
    }

    #[test]
    fn empty_documents_have_no_current_page() {
        let l = layout(0);
        assert_eq!(Scroller::default().current_page(&l, at(0.0)), None);
    }

    #[test]
    fn a_wide_page_starts_at_its_left_edge() {
        let l = Layout::new(&[PAGE], 3.0, 10.0);
        let o = page_origin(&l, at(0.0), 0).unwrap();
        assert_eq!((o.x, o.y), (0.0, 0.0));
    }

    #[test]
    fn page_fits_counts_the_gap() {
        let l = layout(2);
        assert!(page_fits(&l, Rect::new(0.0, 0.0, 200.0, 220.0), 0));
        assert!(!page_fits(&l, Rect::new(0.0, 0.0, 200.0, 219.0), 0));
    }

    #[test]
    fn scroll_bars_round_trip() {
        let bar = Bar::new(300.0, 100.0, 1000.0);
        assert_eq!(bar.size, 0.1);
        assert!((Bar::offset(bar.position, 100.0, 1000.0) - 300.0).abs() < 0.01);
        assert_eq!(Bar::offset(2.0, 100.0, 1000.0), 900.0);
    }

    #[test]
    fn a_document_that_fits_needs_no_bar() {
        let bar = Bar::new(0.0, 1000.0, 400.0);
        assert_eq!((bar.position, bar.size), (0.0, 1.0));
        assert_eq!(Bar::offset(1.0, 1000.0, 400.0), 0.0);
    }

    #[test]
    fn the_current_page_is_the_same_after_coming_back() {
        let layout = layout(5);
        // The end of the document stops both jumps at the same place.
        for page in [3, 4] {
            let mut before = Scroller::default();
            let viewport = Rect {
                height: 600.0,
                ..at(0.0)
            };
            let there = before.go_to_page(&layout, viewport, page).unwrap();
            let spot = before.spot(&layout, there).unwrap();
            assert_eq!(spot.page, page);

            let mut after = Scroller::default();
            let moved = after.resume(&layout, viewport, spot);
            assert_eq!(moved, Some(there));
            assert_eq!(after.current_page(&layout, there), Some(page));
            assert_eq!(after.resume(&layout, there, spot), None);
        }
    }
}
