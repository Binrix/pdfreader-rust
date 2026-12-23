//! Following links, and going back to where they were.

use std::time::{Duration, Instant};

use blatt_view::{PagePoint, Point, Rect};
use slint::{Timer, TimerMode};

use super::{App, with_app};
use crate::address::{self, Address};
use crate::links::{Goal, PageLinks};
use crate::outline::Place;
use crate::selection::CLICK_PAUSE;
use crate::trail::Trail;
use crate::{MainWindow, PointedAt};

/// How long a click waits for the links of its page. They take some milliseconds; after
/// a second the user is doing something else and must not be taken away from it.
const PATIENCE: Duration = Duration::from_secs(1);
/// Height in logical pixels at the lower edge of the view where the address of a link is shown.
const LABEL: f32 = 40.0;

/// A link: its page, and its number there.
type LinkId = (u32, u32);

/// Everything about links that belongs to the open document.
#[derive(Default)]
pub struct Links {
    trail: Trail,
    /// Where the mouse is in logical pixels of the view, if it is there.
    mouse: Option<(f32, f32)>,
    hovered: Option<LinkId>,
    /// What the context menu can copy.
    address: Option<Address>,
    click: Option<Click>,
    jumped: Option<Jumped>,
    /// Opened as soon as this cannot be a double click any more.
    opening: Option<Address>,
    delay: Timer,
}

/// A single click, until the links of its page are known.
#[derive(Debug, Clone, Copy)]
struct Click {
    pressed: PagePoint,
    released: PagePoint,
    time: Instant,
    view: Rect,
}

/// What a click on a link has changed.
struct Jumped {
    from: Rect,
    to: Rect,
    trail: Trail,
}

impl App {
    /// Returns the place in the document at a position of the view in logical pixels, or `None`
    /// outside of the view.
    pub(super) fn page_point(&self, at: (f32, f32)) -> Option<PagePoint> {
        let (layout, view) = self.document.as_ref()?.layout_and_viewport();
        let pixels = |position: f32| f64::from(position * self.view.scale);
        let (x, y) = (pixels(at.0), pixels(at.1));
        let is_inside = (0.0..view.width).contains(&x) && (0.0..view.height).contains(&y);
        is_inside.then(|| layout.to_page(Point::new(view.x + x, view.y + y)))?
    }

    /// Returns the links of a page if they have been read.
    fn links_of(&self, page: u32) -> Option<&PageLinks> {
        self.document.as_ref()?.page_texts.links(page)
    }

    fn link_on_page(&self, point: PagePoint) -> Option<LinkId> {
        let link = self.links_of(point.page)?.at(blatt_text::Point {
            x: point.x as f32,
            y: point.y as f32,
        })?;
        Some((point.page, link))
    }

    /// Returns the link at a position of the view in logical pixels.
    pub(super) fn link_at(&self, at: (f32, f32)) -> Option<LinkId> {
        self.link_on_page(self.page_point(at)?)
    }

    /// Returns what the mouse points at, which decides how it looks.
    pub fn pointed_at(&self, at: (f32, f32)) -> PointedAt {
        if self.link_at(at).is_some() {
            PointedAt::Link
        } else if self.has_text_at(at) {
            PointedAt::Text
        } else {
            PointedAt::Nothing
        }
    }

    /// Notes where the mouse is, in logical pixels of the view.
    pub fn hover(&mut self, at: (f32, f32)) {
        self.links.mouse = Some(at);
        self.update_hover();
    }

    /// Notes that the mouse has left the view.
    ///
    /// That also happens when the context menu opens, so its address stays until the mouse is back.
    pub(super) fn leave_view(&mut self) {
        self.links.mouse = None;
        self.links.hovered = None;
        if let Some(ui) = self.ui.upgrade() {
            ui.set_link_target("".into());
        }
    }

    /// Shows where the link under the mouse leads.
    ///
    /// The document can move under the mouse, so every change of the view needs this.
    pub(super) fn update_hover(&mut self) {
        let Some(mouse) = self.links.mouse else {
            return;
        };
        let hovered = self.link_at(mouse);
        // Without a link here, the address can still be there from before the mouse has left.
        if hovered == self.links.hovered && (hovered.is_some() || self.links.address.is_none()) {
            return;
        }
        self.links.hovered = hovered;
        let goal = hovered.and_then(|(page, link)| self.links_of(page)?.goal(link));
        let shown = goal.map(Goal::shown).unwrap_or_default();
        self.links.address = match goal {
            Some(Goal::Address(address)) => Some(address.clone()),
            _ => None,
        };
        if let Some(ui) = self.ui.upgrade() {
            let logical = |size: f64| size as f32 / self.view.scale;
            let is_low = mouse.1 > logical(self.view.height) - LABEL;
            ui.set_link_target_right(is_low && mouse.0 < logical(self.view.width) / 2.0);
            ui.set_link_target(shown.into());
            ui.set_has_link_address(self.links.address.is_some());
        }
    }

    /// Copies the address that the context menu was opened on.
    pub(super) fn copy_address(&mut self) {
        if let Some(address) = &self.links.address {
            self.copy_text(address.as_str().into());
        }
    }

    /// Takes in a single click: a press at one place, and the release at a position of the view
    /// in logical pixels.
    pub(super) fn clicked(&mut self, pressed: PagePoint, at: (f32, f32)) {
        let (Some(released), Some(document)) = (self.page_point(at), &self.document) else {
            return;
        };
        self.links.click = Some(Click {
            pressed,
            released,
            time: Instant::now(),
            view: document.viewer.viewport(),
        });
        self.follow_click();
    }

    /// Follows the link that has been clicked, as soon as text and links of its page are there.
    pub(super) fn follow_click(&mut self) {
        let (Some(click), Some(document)) = (self.links.click, &self.document) else {
            return;
        };
        if click.time.elapsed() > PATIENCE || click.view != document.viewer.viewport() {
            self.links.click = None;
            return;
        }
        let pages = [click.pressed.page, click.released.page];
        if pages.iter().any(|&page| self.links_of(page).is_none()) {
            return;
        }
        self.links.click = None;
        self.selector.follow(&document.page_texts);
        let link = self.link_on_page(click.pressed);
        if self.selector.span().is_some() || link != self.link_on_page(click.released) {
            return;
        }
        if let Some((page, link)) = link
            && let Some(goal) = self.links_of(page).and_then(|links| links.goal(link))
        {
            self.follow(goal.clone());
        }
    }

    fn follow(&mut self, goal: Goal) {
        match goal {
            Goal::Place(place) => {
                let trail = self.links.trail.clone();
                let view = |app: &Self| app.document.as_ref().map(|d| d.viewer.viewport());
                let from = view(self);
                self.jump_to(place, None);
                self.links.jumped =
                    from.zip(view(self))
                        .map(|(from, to)| Jumped { from, to, trail });
            }
            Goal::Address(address) => {
                self.links.opening = Some(address);
                self.links
                    .delay
                    .start(TimerMode::SingleShot, CLICK_PAUSE, || {
                        with_app(App::open_address);
                    });
            }
            Goal::Blocked(blocked) => self.notify(&blocked.reason()),
        }
    }

    fn open_address(&mut self) {
        self.links.delay.stop();
        if let Some(address) = self.links.opening.take() {
            address::open(address, &self.opener, self.outbox.clone());
        }
    }

    /// Settles what the last click has begun, because the mouse button goes down again.
    ///
    /// A double click selects a word, so its first click must not have followed a link.
    pub(super) fn settle_click(&mut self, is_repeated: bool) {
        self.links.click = None;
        let jumped = self.links.jumped.take();
        if !is_repeated {
            return self.open_address();
        }
        self.links.delay.stop();
        self.links.opening = None;
        if let (Some(jumped), Some(document)) = (jumped, &self.document) {
            let (layout, viewport) = document.layout_and_viewport();
            if viewport == jumped.to {
                let back = Point::new(jumped.from.x, jumped.from.y);
                let moved = self.scroller.scroll_to(layout, viewport, back, false);
                self.links.trail = jumped.trail;
                self.move_to(moved);
            }
        }
    }

    /// Goes to a place and remembers the one it leaves; `entry` is the one of the outline that
    /// leads there.
    pub(super) fn jump_to(&mut self, place: Place, entry: Option<u32>) {
        let Some(document) = &self.document else {
            return;
        };
        let (layout, viewport) = document.layout_and_viewport();
        let here = layout.to_page(Point::new(viewport.x, viewport.y));
        let moved = self
            .scroller
            .go_to_place(layout, viewport, place.page, place.at);
        if let Some(here) = here.filter(|_| moved.is_some()) {
            self.links.trail.leave(here);
        }
        self.sidebar.pin(entry);
        self.search_from = None;
        self.move_to(moved);
    }

    /// Jumps to the top of a page.
    pub(super) fn jump_to_page(&mut self, page: u32) {
        self.jump_to(Place { page, at: None }, None);
    }

    /// Goes back to where the last jump began.
    pub(super) fn go_back(&mut self) {
        self.travel(Trail::back);
    }

    /// Undoes going back.
    pub(super) fn go_forward(&mut self) {
        self.travel(Trail::forward);
    }

    fn travel(&mut self, step: fn(&mut Trail, PagePoint) -> Option<PagePoint>) {
        let Some(document) = &self.document else {
            return;
        };
        let (layout, viewport) = document.layout_and_viewport();
        let here = layout.to_page(Point::new(viewport.x, viewport.y));
        let to = here.and_then(|here| step(&mut self.links.trail, here));
        let Some(to) = to.and_then(|to| layout.from_page(to)) else {
            return;
        };
        let moved = self.scroller.scroll_to(layout, viewport, to, false);
        self.search_from = None;
        self.move_to(moved);
    }

    /// Forgets everything about the links of the document, because another one comes.
    pub(super) fn forget_links(&mut self, ui: &MainWindow) {
        self.links = Links {
            mouse: self.links.mouse,
            ..Links::default()
        };
        ui.set_link_target("".into());
        ui.set_has_link_address(false);
    }
}
