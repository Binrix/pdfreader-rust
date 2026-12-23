//! Brings the window in line with the viewer core.

use std::time::Duration;

use blatt_view::{Point, Rect};
use slint::{Model, Timer};

use super::{App, with_app};
use crate::Area;
use crate::scroll::Bar;
use crate::search::Search;
use crate::strips::Scene;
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
        let Some((_, document)) = &mut self.document else {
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
        let (x, y) = (
            Bar::new(viewport.x, viewport.width, layout.width()),
            Bar::new(viewport.y, viewport.height, layout.height()),
        );
        ui.set_scroll_x(x.position);
        ui.set_scroll_y(y.position);
        ui.set_share_x(x.size);
        ui.set_share_y(y.size);
        let page = self.scroller.current_page(layout, viewport).unwrap_or(0);
        ui.set_page(page as i32 + 1);
        ui.set_page_label(document.labels.of(page).into());
        let scene = Scene {
            pages: &frame.pages,
            viewport,
            scale: layout.scale(),
            origin,
        };
        self.highlights.show(&ui, self.search.as_ref(), &scene);
        let status = self.search.as_ref().map(Search::status);
        ui.set_find_status(status.unwrap_or_default().into());
        ui.set_has_match(self.search.as_ref().is_some_and(|s| s.current().is_some()));
        ui.set_outline_loading(document.outline.is_none());
        let entries = document.outline.as_ref().map_or(0, |o| o.len());
        ui.set_outline_count(entries as i32);
        ui.set_zoom_percent(zoom::percent(viewer.zoom()) as i32);
        ui.set_fits_width(self.zoom == ZoomMode::FitWidth);
        ui.set_fits_page(self.zoom == ZoomMode::FitPage);
        self.show_sidebar(&ui);

        if frame.complete && !std::mem::replace(&mut self.navigation_asked, true) {
            Timer::single_shot(NAVIGATION_DELAY, || with_app(App::read_navigation));
        }
    }
}
