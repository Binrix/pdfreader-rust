//! Brings the window in line with the viewer core.

use std::time::Duration;

use blatt_view::{Point, Rect};
use slint::{Model, Timer};

use super::{App, select, with_app};
use crate::Area;
use crate::scroll::Bar;
use crate::search::Search;
use crate::strips::Scene;
use crate::turns::Turn;
use crate::zoom::{self, ZoomMode};

/// Farthest the view may move from the origin of the tile positions, in
/// pixels, so that positions stay exact in the 32-bit floats of the GUI.
const MAX_DISTANCE: f64 = 100_000.0;
/// Pause between the first complete page and reading outline and labels, in
/// which the window appears.
const NAVIGATION_DELAY: Duration = Duration::from_millis(50);

impl App {
    /// Brings the window in line with the viewer core.
    pub(super) fn show(&mut self) {
        let Some(ui) = self.ui.upgrade() else { return };
        let Some(document) = &mut self.document else {
            return;
        };
        let viewer = &mut document.viewer;
        let viewport = viewer.viewport();
        let far = |a: f64, b: f64| (a - b).abs() > MAX_DISTANCE;
        if far(viewport.x, self.origin.x) || far(viewport.y, self.origin.y) {
            self.origin = Point::new(viewport.x, viewport.y);
        }
        let origin = self.origin;

        let frame = viewer.frame();
        let is_complete = frame.complete;
        let _uploads = self.tiles.show(&frame, origin);
        #[cfg(feature = "bench")]
        if let Some(bench) = &mut self.bench {
            bench.shown(&frame, viewport, _uploads);
            if let Some(search) = &self.search {
                bench.searched(search.current().is_some(), search.is_finished());
            }
        }

        let pages = frame.pages.iter().map(|p| {
            Area::from(Rect::new(
                p.rect.x - origin.x,
                p.rect.y - origin.y,
                p.rect.width,
                p.rect.height,
            ))
        });
        if !self.pages.iter().eq(pages.clone()) {
            self.pages.set_vec(pages.collect::<Vec<_>>());
        }
        ui.set_origin_x((origin.x - viewport.x) as f32);
        ui.set_origin_y((origin.y - viewport.y) as f32);

        let layout = viewer.layout();
        let page = self.scroller.current_page(layout, viewport).unwrap_or(0);
        let room = layout.room(page);
        let (x, y) = (
            Bar::new(viewport.x - room.x, viewport.width, room.width),
            Bar::new(viewport.y, viewport.height, layout.height()),
        );
        ui.set_scroll_x(x.position);
        ui.set_scroll_y(y.position);
        ui.set_share_x(x.size);
        ui.set_share_y(y.size);
        if let Some(mouse) = &self.mouse
            && let Some(point) = mouse.point(layout, viewport, self.view.scale)
            && let Some(slot) = layout.page(point.page)
        {
            let turn = Turn::of(document.edits.pages(), slot);
            self.selector.move_to(turn.place_in_file(point));
        }
        self.selector.follow(&document.page_texts);
        self.selection_changed = false;
        let visible = select::range(&frame.pages);
        self.marked
            .update(self.selector.span(), visible.clone(), &document.page_texts);
        ui.set_has_selection(self.selector.span().is_some());
        ui.set_page(page as i32 + 1);
        ui.set_page_label(document.labels.of(page).into());
        let scene = Scene {
            pages: &frame.pages,
            viewport,
            scale: layout.scale(),
            origin,
            turned: document.edits.pages(),
        };
        self.highlights
            .show_search(&ui, self.search.as_ref(), &scene);
        self.highlights.show_selection(&ui, &self.marked, &scene);
        let status = self.search.as_ref().map(Search::status);
        ui.set_find_status(status.unwrap_or_default().into());
        if self.sidebar.shows_matches() {
            let summary = match &self.search {
                Some(search) => search.summary(),
                None if !ui.get_find_open() => {
                    "Press Ctrl+F and type to list all matches here.".into()
                }
                None if ui.get_find_text().trim().is_empty() => {
                    "Type in the search field to list all matches here.".into()
                }
                // The search begins anew once the first page of another document is there.
                None => "Searching …".into(),
            };
            ui.set_match_summary(summary.into());
        }
        ui.set_has_match(self.search.as_ref().is_some_and(|s| s.current().is_some()));
        ui.set_outline_loading(document.outline.is_none());
        let entries = document.outline.as_ref().map_or(0, |o| o.len());
        ui.set_outline_count(entries as i32);
        ui.set_zoom_percent(zoom::percent(viewer.zoom()) as i32);
        ui.set_fits_width(self.zoom == ZoomMode::FitWidth);
        ui.set_fits_page(self.zoom == ZoomMode::FitPage);
        self.show_sidebar(&ui);
        #[cfg(feature = "bench")]
        if let Some(bench) = self.bench.as_mut().filter(|_| self.sidebar.shows_matches()) {
            let matches = &self.sidebar.matches;
            bench.rows_shown(matches.is_waiting(), matches.size());
        }
        self.show_mark_frames(&visible);
        self.show_note_places(&ui);
        self.show_form(&ui, &visible);
        self.want_texts(visible, frame.complete);
        self.update_hover();
        self.watch_spot();

        if is_complete && !std::mem::replace(&mut self.navigation_asked, true) {
            Timer::single_shot(NAVIGATION_DELAY, || with_app(App::read_navigation));
        }
    }
}
