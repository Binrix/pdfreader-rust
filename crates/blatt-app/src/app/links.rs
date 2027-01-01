//! Following links, and going back to where they were.

use std::time::{Duration, Instant};

use blatt_view::{PagePoint, Point, Rect};

use super::App;
use crate::address::{self, Address};
use crate::links::{Goal, PageLinks, page_after};
use crate::marks::Tool;
use crate::outline::Place;
use crate::spot::Spot;
use crate::trail::{Stop, Trail};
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
    pub trail: Trail,
    /// Where the mouse is in logical pixels of the view, if it is there.
    mouse: Option<(f32, f32)>,
    hovered: Option<LinkId>,
    /// What the context menu can copy.
    address: Option<Address>,
    click: Option<Click>,
    jumped: Option<Jumped>,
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
    from: Spot,
    to: Rect,
    trail: Trail,
}

impl Links {
    /// Forgets the last click, because it was none.
    pub(super) fn forget_click(&mut self) {
        self.click = None;
    }

    /// Forgets what depends on where the pages are, because they have been arranged anew.
    pub(super) fn forget_positions(&mut self) {
        self.click = None;
        self.jumped = None;
        // The next look at what is under the mouse finds it again.
        self.hovered = None;
    }
}

impl App {
    /// Returns the place in the opened file at a position of the view in logical pixels, or `None`
    /// outside of the view. If the user has turned the page, it is where its text has been read.
    pub(super) fn page_point(&self, at: (f32, f32)) -> Option<PagePoint> {
        let document = self.document.as_ref()?;
        let (layout, view) = document.layout_and_viewport();
        let pixels = |position: f32| f64::from(position * self.view.scale);
        let (x, y) = (pixels(at.0), pixels(at.1));
        let is_inside = (0.0..view.width).contains(&x) && (0.0..view.height).contains(&y);
        let place = layout.to_page(Point::new(view.x + x, view.y + y));
        let place = place.filter(|_| is_inside)?;
        Some(document.turn(place.page).place_in_file(place))
    }

    /// Returns the links of a page if they have been read.
    fn links_of(&self, page: u32) -> Option<&PageLinks> {
        self.document.as_ref()?.page_texts.links(page)
    }

    fn link_on_page(&self, point: PagePoint) -> Option<LinkId> {
        let map = self.document.as_ref()?.edits.map();
        // One to a page that has been deleted is none.
        let leads = |goal: &Goal| match goal {
            Goal::Place(place) => map.shown(place.page).is_some(),
            Goal::Step(step) => page_after(*step, point.page, map.len()).is_some(),
            Goal::Address(_) | Goal::Blocked(_) => true,
        };
        let at = blatt_text::Point {
            x: point.x as f32,
            y: point.y as f32,
        };
        let link = self.links_of(point.page)?.at(at, leads)?;
        Some((point.page, link))
    }

    /// Returns the link at a position of the view in logical pixels.
    pub(super) fn link_at(&self, at: (f32, f32)) -> Option<LinkId> {
        self.link_on_page(self.page_point(at)?)
    }

    /// Returns what the mouse points at, which decides how it looks.
    pub fn pointed_at(&self, at: (f32, f32)) -> PointedAt {
        // With a tool in hand, text is what counts.
        let tool = self.marking.tool();
        let has_tool = tool.is_some();
        if tool == Some(Tool::Note) {
            return match self.page_point(at) {
                Some(_) => PointedAt::Place,
                None => PointedAt::Nothing,
            };
        }
        let field = self.open_field_at(at).filter(|_| !has_tool);
        if let Some(is_written) = field {
            if is_written {
                PointedAt::Text
            } else {
                PointedAt::Field
            }
        } else if !has_tool && self.link_at(at).is_some() {
            PointedAt::Link
        } else if !has_tool && self.is_mark_at(at) {
            PointedAt::Mark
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
        self.hover_mark(mouse);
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
    /// A click anywhere else selects the marking or the note there, and with a tool in hand links
    /// are like any other text.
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
        if self.selector.span().is_some() {
            return;
        }
        let link = self.link_on_page(click.pressed);
        if link.is_none() || self.marking.tool().is_some() {
            if self.marking.tool().is_none() && self.mark_at(click.pressed).is_none() {
                self.click_dead_field(click.pressed);
            }
            return self.click_mark(click.pressed, click.released);
        }
        if link != self.link_on_page(click.released) {
            return;
        }
        if let Some((page, link)) = link
            && let Some(goal) = self.links_of(page).and_then(|links| links.goal(link))
        {
            self.follow(goal.clone(), page);
        }
    }

    /// Does what a link on `page` asks for.
    fn follow(&mut self, goal: Goal, page: u32) {
        let trail = self.links.trail.clone();
        let from = self.here();
        match goal {
            Goal::Place(place) => self.jump_to_place(place, None),
            Goal::Step(step) => {
                let count = self.document.as_ref().map_or(0, |d| d.viewer.sizes().len());
                if let Some(page) = page_after(step, page, count) {
                    self.jump_to_page(page);
                }
            }
            Goal::Address(address) => {
                return address::open(address, &self.opener, self.outbox.clone());
            }
            Goal::Blocked(blocked) => return self.notify(&blocked.reason()),
        }
        let to = self.document.as_ref().map(|d| d.viewer.viewport());
        self.links.jumped = from.zip(to).map(|(from, to)| Jumped { from, to, trail });
    }

    /// Settles what the last click has begun, because the mouse button goes down again.
    ///
    /// A double click selects a word, so the jump of its first click is taken back. An address
    /// stays open: waiting for a second click would delay every single one.
    pub(super) fn settle_click(&mut self, is_repeated: bool) {
        self.links.click = None;
        let jumped = self.links.jumped.take().filter(|_| is_repeated);
        let view = self.document.as_ref().map(|d| d.viewer.viewport());
        if let Some(jumped) = jumped.filter(|jumped| Some(jumped.to) == view) {
            self.links.trail = jumped.trail;
            self.go_back_to(jumped.from);
        }
    }

    /// Goes to a place in the opened file, unless its page has been deleted; `entry` is the one of
    /// the outline that leads there.
    pub(super) fn jump_to_place(&mut self, place: Place, entry: Option<u32>) {
        let map = self.document.as_ref().map(|document| document.edits.map());
        if let Some(page) = map.and_then(|map| map.shown(place.page)) {
            self.jump_to(page, place.at, entry);
        }
    }

    /// Goes to a page, or to a point on it as the opened file has it, and remembers the place it
    /// leaves.
    fn jump_to(&mut self, page: u32, at: Option<(f32, f32)>, entry: Option<u32>) {
        let here = self.here();
        let fitted = self.fit_row(page);
        let Some(document) = &self.document else {
            return;
        };
        let (layout, viewport) = document.layout_and_viewport();
        let turn = document.turn(page);
        let at = at.map(|(x, y)| {
            let shown = turn.shown(blatt_text::Point { x, y });
            (shown.x, shown.y)
        });
        let moved = self.scroller.go_to_place(layout, viewport, page, at);
        if let Some(here) = here.filter(|_| fitted || moved.is_some()) {
            self.leave_behind(here);
        }
        self.sidebar.pin(entry);
        self.search_from = None;
        self.move_to(moved);
    }

    /// Jumps to the top of a page.
    pub fn jump_to_page(&mut self, page: u32) {
        self.jump_to(page, None, None);
    }

    /// Remembers a place, to come back to it.
    pub(super) fn leave_behind(&mut self, here: Spot) {
        let map = self.document.as_ref().map(|document| document.edits.map());
        if let Some(stop) = map.and_then(|map| Stop::new(here, map)) {
            self.links.trail.leave(stop);
        }
    }

    /// Goes back to where the last jump began.
    pub(super) fn go_back(&mut self) {
        self.travel(Trail::back);
    }

    /// Undoes going back.
    pub(super) fn go_forward(&mut self) {
        self.travel(Trail::forward);
    }

    fn travel(&mut self, step: fn(&mut Trail, Stop) -> Option<Spot>) {
        let map = self.document.as_ref().map(|document| document.edits.map());
        let here = map.and_then(|map| Stop::new(self.here()?, map));
        if let Some(to) = here.and_then(|here| step(&mut self.links.trail, here)) {
            self.go_back_to(to);
        }
    }

    /// Returns where the user is.
    pub(super) fn here(&self) -> Option<Spot> {
        let (layout, viewport) = self.document.as_ref()?.layout_and_viewport();
        self.scroller.spot(layout, viewport)
    }

    /// Goes to where the user has been before.
    fn go_back_to(&mut self, spot: Spot) {
        self.fit_row(spot.page);
        let Some(document) = &self.document else {
            return;
        };
        let (layout, viewport) = document.layout_and_viewport();
        let moved = self.scroller.go_back_to(layout, viewport, spot);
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
