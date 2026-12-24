//! Changing how the pages are arranged, and turning them one row at a time.

use blatt_view::{Arrangement, PagePoint, Point, Rect};

use super::App;
use crate::MainWindow;
use crate::scroll;
use crate::spot::Spot;
use crate::zoom::{RowSize, ZoomMode};

/// The place that a change of the arrangement has kept.
///
/// Another arrangement can show it only in part, for example the line at the top but not the
/// page below. Whoever tries one after another comes back to where they were nevertheless.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Arranged {
    spot: Spot,
    /// The view after it and the current page there. Once one of them is another one, the
    /// place is history.
    view: Rect,
    page: Option<u32>,
}

/// Brings the menu and the toolbar in line with the arrangement.
pub(super) fn show_arrangement(ui: &MainWindow, arrangement: Arrangement) {
    ui.set_two_pages(arrangement.pairs);
    ui.set_cover_page(arrangement.cover);
    ui.set_page_by_page(arrangement.paged);
}

impl App {
    /// Returns whether only one row of pages is in view at a time.
    pub(super) fn is_paged(&self) -> bool {
        self.settings.arrangement.paged
    }

    /// Arranges the pages in another way. What the user is reading stays in view.
    pub fn rearrange(&mut self, arrangement: Arrangement) {
        self.settings.arrangement = arrangement;
        if let Some(ui) = self.ui.upgrade() {
            show_arrangement(&ui, arrangement);
        }
        self.scroller.stop();
        self.page_turns = Default::default();
        let match_in_view = self.current_match().filter(|&(page, area)| {
            let area = self.in_document(page, area);
            let view = self.document.as_ref().map(|d| d.viewer.viewport());
            area.zip(view).is_some_and(|(a, view)| a.intersects(&view))
        });
        let Some(document) = &mut self.document else {
            return;
        };
        let (layout, viewport) = document.layout_and_viewport();
        let page = self.scroller.current_page(layout, viewport);
        let kept = self
            .arranged
            .take()
            .filter(|kept| (kept.view, kept.page) == (viewport, page));
        let Some(spot) = kept
            .map(|kept| kept.spot)
            .or_else(|| self.scroller.spot(layout, viewport))
        else {
            return;
        };
        let viewer = &mut document.viewer;
        let row = RowSize::of(arrangement, viewer.sizes(), spot.page);
        let zoom = row.map_or(viewer.zoom(), |row| self.zoom.zoom(row, self.view));
        let size = (self.view.width, self.view.height);
        let plan = viewer.arrange(arrangement, zoom, self.view.scale, size, |layout, start| {
            let found = spot.viewport(layout, start).unwrap_or(start);
            scroll::with_page(layout, found, spot.page)
        });
        document.queue.replace(plan.jobs);
        let (layout, viewport) = document.layout_and_viewport();
        self.scroller.rearrange(layout, viewport, spot);
        self.origin = Point::new(viewport.x, viewport.y);
        // These hold positions of the old arrangement.
        self.links.forget_positions();
        if let Some((page, area)) = match_in_view
            && let Some(area_now) = self.in_document(page, area)
            && !area_now.intersects(&viewport)
        {
            self.reveal(page, area);
        }
        if let Some(document) = &self.document {
            let (layout, view) = document.layout_and_viewport();
            let page = self.scroller.current_page(layout, view);
            self.arranged = Some(Arranged { spot, view, page });
        }
        self.show();
    }

    /// Returns where an area of a page, given in points, is in the document.
    fn in_document(&self, page: u32, area: Rect) -> Option<Rect> {
        let layout = self.document.as_ref()?.viewer.layout();
        let corner = |x, y| layout.from_page(PagePoint { page, x, y });
        let start = corner(area.x, area.y)?;
        let end = corner(area.right(), area.bottom())?;
        Some(Rect::new(
            start.x,
            start.y,
            end.x - start.x,
            end.y - start.y,
        ))
    }

    /// Gives the row of `page` the zoom that fits it, if the user turns pages one by one, and
    /// goes to its start. Returns whether that was necessary.
    ///
    /// Pages of one size share one zoom. While scrolling it stays as it is, because rows of
    /// different size can be in view at once. Call this before going to a page, because it
    /// changes the positions of all of them.
    pub(super) fn fit_row(&mut self, page: u32) -> bool {
        let Some(document) = &mut self.document else {
            return false;
        };
        let viewer = &mut document.viewer;
        let arrangement = viewer.arrangement();
        if !arrangement.paged || matches!(self.zoom, ZoomMode::Percent(_)) {
            return false;
        }
        let Some(row) = RowSize::of(arrangement, viewer.sizes(), page) else {
            return false;
        };
        let zoom = self.zoom.zoom(row, self.view);
        if zoom == viewer.zoom() {
            return false;
        }
        self.scroller.stop();
        let size = (self.view.width, self.view.height);
        let plan = viewer.arrange(arrangement, zoom, self.view.scale, size, |layout, start| {
            let origin = scroll::page_origin(layout, start, page);
            origin.map_or(start, |Point { x, y }| {
                layout.clamp_to(Rect { x, y, ..start }, page)
            })
        });
        document.queue.replace(plan.jobs);
        let viewport = document.viewer.viewport();
        self.origin = Point::new(viewport.x, viewport.y);
        true
    }

    /// Scrolls down by a distance in device pixels, or up if it is negative. At the end of a
    /// row that is alone in view, turns to the next one instead.
    pub fn scroll_or_turn(&mut self, dy: f64, smooth: bool) {
        if self.is_paged() && self.is_at_end(dy) {
            self.turn(dy < 0.0);
        } else {
            self.scroll_by(0.0, dy, smooth);
        }
    }

    /// Returns whether there is nothing left to scroll down, or up if `dy` is negative.
    pub(super) fn is_at_end(&self, dy: f64) -> bool {
        self.document.as_ref().is_some_and(|document| {
            let (layout, viewport) = document.layout_and_viewport();
            self.scroller.is_at_end(layout, viewport, dy)
        })
    }

    /// Turns to the start of the next row, or to the end of the previous one if `up`.
    pub(super) fn turn(&mut self, up: bool) {
        let Some(page) = self.row_beside(up) else {
            return;
        };
        self.fit_row(page);
        let Some(document) = &self.document else {
            return;
        };
        let (layout, viewport) = document.layout_and_viewport();
        let moved = self.scroller.turn_to(layout, viewport, page, up);
        self.move_to(moved);
    }

    /// Returns the first page of the row after that of the current page, or before it if `up`.
    pub(super) fn row_beside(&self, up: bool) -> Option<u32> {
        let (layout, viewport) = self.document.as_ref()?.layout_and_viewport();
        let row = layout.row_of(self.scroller.current_page(layout, viewport)?)?;
        let page = if up {
            row.pages.start.checked_sub(1)?
        } else {
            row.pages.end
        };
        Some(layout.row_of(page)?.pages.start)
    }
}
