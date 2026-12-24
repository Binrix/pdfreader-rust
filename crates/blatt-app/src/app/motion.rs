//! Commands, scrolling, zooming and fitting pages to the view.

use std::time::{Duration, Instant};

use blatt_view::{Point, Rect};
use slint::TimerMode;

use super::{App, view, with_app};
use crate::SidebarTab;
use crate::keys::Command;
use crate::pixels::Viewer;
use crate::scroll::{self, Bar};
use crate::settings::Tab;
use crate::zoom::{self, ZoomMode};

/// Slint reports 60 pixels per wheel notch; browsers scroll by about 100.
pub(super) const WHEEL_FACTOR: f32 = 100.0 / 60.0;
/// Wheel movements from this size on are notches and get eased. Smaller ones
/// come from touchpads, which move smoothly by themselves.
pub(super) const NOTCH: f32 = 30.0;
/// Distance per arrow key in logical pixels.
const LINE: f64 = 60.0;
/// Share of the view that a page key moves by; the rest helps to find the line again.
const SCREEN: f64 = 0.9;
/// Interval of the animation timer, twice per frame at 120 Hz.
const TICK: Duration = Duration::from_millis(4);

impl App {
    /// Carries out a command from keyboard, menu or toolbar.
    pub fn run(&mut self, command: Command) {
        if command == Command::Open {
            return self.choose_file();
        }
        let Some(document) = &self.document else {
            return;
        };
        let zoom = document.viewer.zoom();
        let (layout, viewport) = document.layout_and_viewport();
        let page = self.scroller.current_page(layout, viewport).unwrap_or(0);
        let paged = self.zoom == ZoomMode::FitPage && scroll::page_fits(layout, viewport, page);
        let line = LINE * f64::from(self.view.scale);
        let screen = viewport.height * SCREEN;
        let sideways = layout.width() > viewport.width;
        match command {
            Command::Open
            | Command::EnterPage
            | Command::Find
            | Command::Leave
            | Command::ToggleSidebar => {}
            Command::Copy => self.copy(),
            Command::SelectAll => self.select_all(),
            Command::Back => self.go_back(),
            Command::Forward => self.go_forward(),
            Command::FindNext => self.find_step(1),
            Command::FindPrevious => self.find_step(-1),
            Command::ZoomIn => self.set_zoom(zoom::step(zoom, 1), None),
            Command::ZoomOut => self.set_zoom(zoom::step(zoom, -1), None),
            Command::ActualSize => self.set_zoom(ZoomMode::Percent(100), None),
            Command::FitWidth => self.set_zoom(ZoomMode::FitWidth, None),
            Command::FitPage => self.set_zoom(ZoomMode::FitPage, None),
            Command::LineUp => self.scroll_by(0.0, -line, true),
            Command::LineDown => self.scroll_by(0.0, line, true),
            Command::LineLeft if sideways => self.scroll_by(-line, 0.0, true),
            Command::LineRight if sideways => self.scroll_by(line, 0.0, true),
            Command::LineLeft => self.go_to_page(page.saturating_sub(1)),
            Command::LineRight => self.go_to_page(page + 1),
            Command::ScreenUp if paged => self.go_to_page(page.saturating_sub(1)),
            Command::ScreenDown if paged => self.go_to_page(page + 1),
            Command::ScreenUp => self.scroll_by(0.0, -screen, true),
            Command::ScreenDown => self.scroll_by(0.0, screen, true),
            Command::Start => self.scroll_by(0.0, f64::MIN / 2.0, false),
            Command::End => self.scroll_by(0.0, f64::MAX / 2.0, false),
        }
    }

    /// Goes to the page whose label or number the user typed; anything else changes nothing.
    pub fn go_to(&mut self, text: &str) {
        let Some(document) = &self.document else {
            return;
        };
        let count = document.viewer.layout().pages().len() as u32;
        if let Some(page) = document.labels.find(text, count) {
            self.jump_to_page(page);
        }
    }

    /// Turns to a page; unlike after a jump, there is no going back.
    pub(super) fn go_to_page(&mut self, page: u32) {
        let Some(document) = &self.document else {
            return;
        };
        let (layout, viewport) = document.layout_and_viewport();
        if page as usize >= layout.pages().len() {
            return;
        }
        let moved = self.scroller.go_to_page(layout, viewport, page);
        self.sidebar.pin(None);
        self.search_from = None;
        self.move_to(moved);
    }

    pub(super) fn wheel(&mut self, delta: (f32, f32), at: (f32, f32), ctrl: bool, shift: bool) {
        let scale = self.view.scale;
        if ctrl {
            let steps = self.wheel_zoom.add(delta.1);
            if steps != 0
                && let Some(document) = &self.document
            {
                let mode = zoom::step(document.viewer.zoom(), steps);
                let anchor = Point::new(f64::from(at.0 * scale), f64::from(at.1 * scale));
                self.set_zoom(mode, Some(anchor));
            }
            return;
        }
        let (dx, dy) = if shift && delta.0 == 0.0 {
            (delta.1, 0.0)
        } else {
            delta
        };
        let distance = |d: f32| -f64::from(d * WHEEL_FACTOR * scale);
        let notch = dx.abs().max(dy.abs()) >= NOTCH;
        self.scroll_by(distance(dx), distance(dy), notch);
    }

    /// Scrolls by a distance in device pixels.
    pub fn scroll_by(&mut self, dx: f64, dy: f64, smooth: bool) {
        let Some(document) = &self.document else {
            return;
        };
        let (layout, viewport) = document.layout_and_viewport();
        let moved = self.scroller.scroll_by(layout, viewport, dx, dy, smooth);
        self.move_to(moved);
    }

    pub(super) fn scroll_bar(&mut self, x: Option<f32>, y: Option<f32>) {
        let Some(document) = &self.document else {
            return;
        };
        let (layout, viewport) = document.layout_and_viewport();
        let to = Point::new(
            x.map_or(viewport.x, |p| {
                Bar::offset(p, viewport.width, layout.width())
            }),
            y.map_or(viewport.y, |p| {
                Bar::offset(p, viewport.height, layout.height())
            }),
        );
        let moved = self.scroller.scroll_to(layout, viewport, to, false);
        self.move_to(moved);
    }

    /// Follows up on a call to the scroller: shows the new viewport or starts the animation.
    pub(super) fn move_to(&mut self, viewport: Option<Rect>) {
        if let Some(viewport) = viewport
            && let Some(document) = &mut self.document
        {
            let plan = document.viewer.set_viewport(viewport);
            document.queue.replace(plan.jobs);
        }
        self.animate();
        // Even without a movement the current page can change, see `Scroller::current_page`.
        self.show();
    }

    /// Returns whether something moves by itself from frame to frame.
    pub(super) fn is_moving(&self) -> bool {
        self.scroller.is_active() || self.sidebar.is_active() || self.scrolls_at_edge()
    }

    pub(super) fn animate(&mut self) {
        if !self.is_moving() {
            self.animation.stop();
        } else if !self.animation.running() {
            self.last_step = Instant::now();
            self.animation.start(TimerMode::Repeated, TICK, || {
                with_app(|app| {
                    if app.frames_announced {
                        // The step itself waits for the frame, so its position fits the frame's time.
                        app.redraw();
                    } else {
                        app.step();
                    }
                });
            });
        }
    }

    pub(super) fn step(&mut self) {
        let Some(document) = &self.document else {
            return;
        };
        let now = Instant::now();
        let elapsed = now.duration_since(self.last_step);
        self.last_step = now;
        self.sidebar.advance(elapsed);
        let mut viewport = self.scroller.advance(document.viewer.viewport(), elapsed);
        if let Some((dx, dy)) = self.edge_step(elapsed)
            && let Some(document) = &self.document
        {
            let (layout, old) = document.layout_and_viewport();
            viewport = self.scroller.scroll_by(layout, old, dx, dy, false);
        }
        self.move_to(viewport);
    }

    /// Changes the zoom; `anchor` is the point of the view that stays in place.
    pub fn set_zoom(&mut self, mode: ZoomMode, anchor: Option<Point>) {
        self.zoom = mode;
        self.settings.zoom = mode;
        self.scroller.stop();
        let Some(document) = &mut self.document else {
            return;
        };
        let viewer = &mut document.viewer;
        let viewport = viewer.viewport();
        let page = self
            .scroller
            .current_page(viewer.layout(), viewport)
            .unwrap_or(0);
        let Some(slot) = viewer.layout().page(page) else {
            return;
        };
        let zoom = mode.zoom(slot.size, self.view);
        let anchor =
            anchor.unwrap_or_else(|| Point::new(viewport.width / 2.0, viewport.height / 2.0));
        let mut plan = viewer.set_zoom(zoom, anchor);
        if let Some(fitted) = fitted_viewport(viewer, mode, page) {
            plan = viewer.set_viewport(fitted);
        }
        document.queue.replace(plan.jobs);
        // Everything moves anyway: the best moment for exact positions.
        let viewport = viewer.viewport();
        self.origin = Point::new(viewport.x, viewport.y);
        self.show();
    }

    /// Reads the size of the document view and adapts to it.
    pub(super) fn view_changed(&mut self) {
        let Some(ui) = self.ui.upgrade() else { return };
        let sidebar_changed = self.sidebar.read_window(&ui);
        self.settings.sidebar_open = ui.get_sidebar_open();
        self.settings.sidebar_width = ui.get_sidebar_width();
        self.settings.sidebar_tab = match ui.get_sidebar_tab() {
            SidebarTab::Outline => Tab::Outline,
            SidebarTab::Thumbnails => Tab::Thumbnails,
        };
        let (width, height) = (ui.get_view_width(), ui.get_view_height());
        let now = view(
            f64::from(width).round(),
            f64::from(height).round(),
            ui.get_device_scale(),
        );
        // A minimized window has no size worth adapting to.
        if now == self.view || width < 1.0 || height < 1.0 {
            if sidebar_changed {
                self.show();
            }
            return;
        }
        self.view = now;
        self.settings.view = (now.width, now.height);
        self.settings.device_scale = now.scale;
        self.remember_window(&ui);
        self.fit_or_resume();
        self.show();
    }

    /// Gives the document the current size of the view.
    pub(super) fn fit_view(&mut self) {
        let Some(document) = &mut self.document else {
            return;
        };
        let viewer = &mut document.viewer;
        if viewer.device_scale() != self.view.scale {
            viewer.set_device_scale(self.view.scale);
        }
        let old = viewer.viewport();
        let plan = viewer.set_viewport(viewer.layout().clamp_viewport(Rect::new(
            old.x + (old.width - self.view.width) / 2.0,
            old.y,
            self.view.width,
            self.view.height,
        )));
        document.queue.replace(plan.jobs);
        // Fitted pages follow the view, and the user may have zoomed while the
        // document was opening.
        let page = self
            .scroller
            .current_page(viewer.layout(), viewer.viewport());
        let size = page.and_then(|p| viewer.layout().page(p)).map(|p| p.size);
        if size.is_some_and(|size| self.zoom.zoom(size, self.view) != viewer.zoom()) {
            let top = Point::new(self.view.width / 2.0, 0.0);
            self.set_zoom(self.zoom, Some(top));
        }
    }
}

/// Returns where the view belongs after fitting a page, or `None` for fixed zooms.
fn fitted_viewport(viewer: &Viewer, mode: ZoomMode, page: u32) -> Option<Rect> {
    let (layout, viewport) = (viewer.layout(), viewer.viewport());
    let origin = scroll::page_origin(layout, viewport, page)?;
    let y = match mode {
        ZoomMode::Percent(_) => return None,
        ZoomMode::FitWidth => viewport.y,
        ZoomMode::FitPage => origin.y,
    };
    Some(layout.clamp_viewport(Rect {
        x: origin.x,
        y,
        ..viewport
    }))
}
