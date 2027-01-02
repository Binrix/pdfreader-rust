//! Commands, scrolling, zooming and fitting pages to the view.

use std::time::{Duration, Instant};

use blatt_doc::Rotation;
use blatt_view::{Arrangement, Point, Rect};
use slint::TimerMode;

use super::pages::Way;
use super::{App, view, with_app};
use crate::keys::Command;
use crate::page_turns::Wheel;
use crate::pixels::Viewer;
use crate::scroll::{self, Bar};
use crate::zoom::{self, RowSize, ZoomMode};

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

/// Returns whether what the user is writing has to be done before a command. Those that only move
/// the view leave it as it is, and so does the choice of a color.
fn ends_writing(command: Command) -> bool {
    !matches!(
        command,
        Command::PickInk(_)
            | Command::ZoomIn
            | Command::ZoomOut
            | Command::ActualSize
            | Command::FitWidth
            | Command::FitPage
            | Command::TogglePairs
            | Command::ToggleCover
            | Command::TogglePaged
            | Command::Copy
    )
}

/// Returns whether a command does nothing but scroll. What somebody writes in a field stays a draft
/// then, and they go on with it wherever the view has gone.
fn scrolls(command: Command) -> bool {
    matches!(
        command,
        Command::ScreenUp
            | Command::ScreenDown
            | Command::LineUp
            | Command::LineDown
            | Command::LineLeft
            | Command::LineRight
    )
}

/// Returns where an arrow key points to, right and down.
fn direction(command: Command) -> Option<(f32, f32)> {
    Some(match command {
        Command::LineUp => (0.0, -1.0),
        Command::LineDown => (0.0, 1.0),
        Command::LineLeft => (-1.0, 0.0),
        Command::LineRight => (1.0, 0.0),
        _ => return None,
    })
}

impl App {
    /// Carries out a command from keyboard, menu or toolbar.
    pub fn run(&mut self, command: Command) {
        if command == Command::Open {
            return self.choose_file();
        }
        if command != Command::Delete {
            self.marking.goes_on();
        }
        if ends_writing(command) {
            self.finish_note();
            if !scrolls(command) {
                self.finish_field(command == Command::Save);
            }
            if self.saving.is_about_comments() {
                return self.postpone(command);
            }
        }
        if let Some((right, down)) = direction(command)
            && self.nudge_note(right, down)
        {
            return;
        }
        let Some(document) = &self.document else {
            return;
        };
        let zoom = document.viewer.zoom();
        let (layout, viewport) = document.layout_and_viewport();
        let page = self.scroller.current_page(layout, viewport).unwrap_or(0);
        // Turning pages has a rule of its own for the ends of a page.
        let whole = self.zoom == ZoomMode::FitPage
            && !self.is_paged()
            && scroll::row_fits(layout, viewport, page);
        let line = LINE * f64::from(self.view.scale);
        let screen = viewport.height * SCREEN;
        let sideways = layout.room(page).width > viewport.width;
        let arrangement = self.settings.arrangement;
        match command {
            Command::Open
            | Command::EnterPage
            | Command::Find
            | Command::ListMatches
            | Command::Leave
            | Command::ToggleSidebar => {}
            Command::Save => self.save_only(),
            Command::SaveAs => self.save_only_as(),
            Command::ToggleEditing => self.toggle_editing(),
            Command::Undo => self.undo(),
            Command::Redo => self.redo(),
            Command::RotateRight => self.rotate(Rotation::R90),
            Command::RotateLeft => self.rotate(Rotation::R270),
            Command::Mark(kind) => self.mark(kind),
            Command::TakeNote => self.take_note(),
            Command::AddNote => self.add_note_there(),
            Command::Write => self.enter(),
            Command::WriteThere => self.write_there(),
            Command::PickInk(ink) => self.pick_ink(ink),
            Command::NextMark => self.step_mark(true),
            Command::PreviousMark => self.step_mark(false),
            Command::SelectMark => self.select_mark(),
            Command::DeleteMark => self.delete_mark(),
            Command::Delete => self.delete(),
            Command::DeletePages => self.delete_pages(),
            Command::MovePagesUp => self.move_pages(Way::Up),
            Command::MovePagesDown => self.move_pages(Way::Down),
            Command::MovePagesFirst => self.move_pages(Way::First),
            Command::MovePagesLast => self.move_pages(Way::Last),
            #[cfg(windows)]
            Command::Print => self.print(false),
            #[cfg(windows)]
            Command::PrintPage => self.print(true),
            #[cfg(not(windows))]
            Command::Print | Command::PrintPage => {}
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
            Command::TogglePairs => self.rearrange(Arrangement {
                pairs: !arrangement.pairs,
                ..arrangement
            }),
            Command::ToggleCover => self.rearrange(Arrangement {
                cover: !arrangement.cover,
                ..arrangement
            }),
            Command::TogglePaged => self.rearrange(Arrangement {
                paged: !arrangement.paged,
                ..arrangement
            }),
            Command::LineUp => self.scroll_or_turn(-line, true),
            Command::LineDown => self.scroll_or_turn(line, true),
            Command::LineLeft if sideways => self.scroll_by(-line, 0.0, true),
            Command::LineRight if sideways => self.scroll_by(line, 0.0, true),
            Command::LineLeft => self.go_to_row(true),
            Command::LineRight => self.go_to_row(false),
            Command::ScreenUp if whole => self.go_to_row(true),
            Command::ScreenDown if whole => self.go_to_row(false),
            Command::ScreenUp => self.scroll_or_turn(-screen, true),
            Command::ScreenDown => self.scroll_or_turn(screen, true),
            Command::Start => self.go_to_end(true),
            Command::End => self.go_to_end(false),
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

    /// Goes to the start of the next page or pair, or of the previous one if `up`.
    fn go_to_row(&mut self, up: bool) {
        // Before the first one, the start of that one is left.
        if let Some(page) = self.row_beside(up).or(up.then_some(0)) {
            self.go_to_page(page);
        }
    }

    /// Goes to the end of the document, or to its start if `up`.
    fn go_to_end(&mut self, up: bool) {
        let Some(document) = &self.document else {
            return;
        };
        if !self.is_paged() {
            let far = if up { f64::MIN / 2.0 } else { f64::MAX / 2.0 };
            return self.scroll_by(0.0, far, false);
        }
        let last = document.viewer.sizes().len().saturating_sub(1);
        let page = if up { 0 } else { last as u32 };
        self.fit_row(page);
        if let Some(document) = &self.document {
            let (layout, viewport) = document.layout_and_viewport();
            let moved = self.scroller.turn_to(layout, viewport, page, !up);
            self.move_to(moved);
        }
    }

    /// Turns to a page; unlike after a jump, there is no going back.
    pub(super) fn go_to_page(&mut self, page: u32) {
        let pages = self.document.as_ref().map_or(0, |d| d.viewer.sizes().len());
        if page as usize >= pages {
            return;
        }
        self.fit_row(page);
        let Some(document) = &self.document else {
            return;
        };
        let (layout, viewport) = document.layout_and_viewport();
        let moved = self.scroller.go_to_page(layout, viewport, page);
        self.sidebar.pin(None);
        self.search_from = None;
        self.move_to(moved);
    }

    pub(super) fn wheel(&mut self, delta: (f32, f32), at: (f32, f32), ctrl: bool, shift: bool) {
        let scale = self.view.scale;
        if !ctrl && !shift && delta.1 != 0.0 && self.scroll_options(at, delta.1) {
            return;
        }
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
        if !self.is_paged() {
            return self.scroll_by(distance(dx), distance(dy), notch);
        }
        if dx != 0.0 {
            self.scroll_by(distance(dx), 0.0, notch);
        }
        if dy != 0.0 {
            let is_at_end = self.is_at_end(distance(dy));
            match self.page_turns.wheel(dy, is_at_end, Instant::now()) {
                Wheel::Scroll => self.scroll_by(0.0, distance(dy), notch),
                Wheel::Turn => self.turn(dy > 0.0),
                Wheel::Nothing => {}
            }
        }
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
        let page = layout.row_in(viewport).map_or(0, |row| row.pages.start);
        let room = layout.room(page);
        let to = Point::new(
            x.map_or(viewport.x, |p| {
                room.x + Bar::offset(p, viewport.width, room.width)
            }),
            y.map_or(viewport.y, |p| {
                Bar::offset(p, viewport.height, layout.height())
            }),
        );
        if self.is_paged() && y.is_some() {
            // The row that fills most of a view there.
            let middle = to.y + viewport.height / 2.0;
            let row = layout.row_in(Rect {
                y: middle,
                ..viewport
            });
            let page = row.map_or(0, |row| row.pages.start);
            if self.fit_row(page) {
                return self.move_to(None);
            }
            let Some(document) = &self.document else {
                return;
            };
            let (layout, viewport) = document.layout_and_viewport();
            let moved = self.scroller.scroll_in(layout, viewport, page, to);
            return self.move_to(moved);
        }
        let moved = self.scroller.scroll_to(layout, viewport, to, false);
        self.move_to(moved);
    }

    /// Follows up on a call to the scroller: shows the new viewport or starts the animation.
    pub(super) fn move_to(&mut self, viewport: Option<Rect>) {
        if let Some(viewport) = viewport
            && let Some(document) = &mut self.document
        {
            let plan = document.viewer.set_viewport(viewport);
            document.render(plan);
        }
        self.animate();
        // Even without a movement the current page can change, see `Scroller::current_page`.
        self.show();
    }

    /// Returns whether something moves by itself from frame to frame.
    pub(super) fn is_moving(&self) -> bool {
        self.scroller.is_active()
            || self.sidebar.is_active()
            || self.scrolls_at_edge()
            || self.drags_past_edge()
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
        if self.document.is_none() {
            return;
        }
        let now = Instant::now();
        let elapsed = now.duration_since(self.last_step);
        self.last_step = now;
        self.sidebar.advance(elapsed);
        self.drag_on(elapsed);
        let past_end = self.edge_speed().1;
        let drags_on = self.is_paged() && past_end != 0.0 && self.is_at_end(f64::from(past_end));
        if self.page_turns.drag(drags_on.then_some(elapsed)) {
            return self.turn(past_end < 0.0);
        }
        let Some(document) = &self.document else {
            return;
        };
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
        let Some(row) = RowSize::of(viewer.arrangement(), viewer.sizes(), page) else {
            return;
        };
        let zoom = mode.zoom(row, self.view);
        let anchor =
            anchor.unwrap_or_else(|| Point::new(viewport.width / 2.0, viewport.height / 2.0));
        let mut plan = viewer.set_zoom(zoom, anchor);
        if let Some(fitted) = fitted_viewport(viewer, mode, page) {
            plan = viewer.set_viewport(fitted);
        }
        document.render(plan);
        // Everything moves anyway: the best moment for exact positions.
        let viewport = document.viewer.viewport();
        self.origin = Point::new(viewport.x, viewport.y);
        self.show();
    }

    /// Reads the size of the document view and adapts to it.
    pub(super) fn view_changed(&mut self) {
        let Some(ui) = self.ui.upgrade() else { return };
        let old = self.sidebar.state();
        let sidebar_changed = self.sidebar.read_window(&ui);
        self.sidebar_changed(old);
        self.settings.sidebar_width = ui.get_sidebar_width();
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
        if viewer.arrangement() != self.settings.arrangement {
            // It has changed while the document was opening.
            let spot = self.scroller.spot(viewer.layout(), viewer.viewport());
            viewer.arrange(
                self.settings.arrangement,
                viewer.zoom(),
                self.view.scale,
                (self.view.width, self.view.height),
                |layout, start| {
                    spot.and_then(|spot| spot.viewport(layout, start))
                        .unwrap_or(start)
                },
            );
        }
        let old = viewer.viewport();
        let plan = viewer.set_viewport(viewer.layout().clamp_viewport(Rect::new(
            old.x + (old.width - self.view.width) / 2.0,
            old.y,
            self.view.width,
            self.view.height,
        )));
        document.render(plan);
        let viewer = &document.viewer;
        // Fitted pages follow the view, and the user may have zoomed while the
        // document was opening.
        let page = self
            .scroller
            .current_page(viewer.layout(), viewer.viewport());
        let row = page.and_then(|p| RowSize::of(viewer.arrangement(), viewer.sizes(), p));
        if row.is_some_and(|row| self.zoom.zoom(row, self.view) != viewer.zoom()) {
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
    let fitted = Rect {
        x: origin.x,
        y,
        ..viewport
    };
    Some(layout.clamp_to(fitted, page))
}
