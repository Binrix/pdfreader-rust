//! The pages in the thumbnails: selecting them, and deleting and moving those that are selected.

use std::time::Duration;

use blatt_doc::{DeletePages, MovePages};

use super::App;
use crate::edge_scroll::EdgeScroll;
use crate::keys::ListKey;
use crate::page_set::PageSet;
use crate::selection::CLICK_DISTANCE;
use crate::sidebar::Dragged;
use crate::thumbs::Gap;

/// The mouse on the thumbnails, while its button is held. All positions are logical pixels of the
/// list.
pub struct PageDrag {
    /// The page where the button went down.
    page: u32,
    press: (f32, f32),
    at: (f32, f32),
    /// Whether pages are being moved. A hand that trembles while it clicks does not mean that.
    is_moving: bool,
    edge: EdgeScroll,
}

/// Where to move pages with the keyboard.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Way {
    /// By one place.
    Up,
    Down,
    /// To the beginning or the end of the document.
    First,
    Last,
}

impl Way {
    /// Returns in front of which page, or behind all `count` of them, `pages` have to go. They are
    /// in ascending order.
    fn target(self, pages: &[u32], count: usize) -> usize {
        let (first, last) = (pages.first(), pages.last());
        match self {
            Self::Up => first.map_or(0, |&first| first.saturating_sub(1) as usize),
            Self::Down => last.map_or(count, |&last| last as usize + 2),
            Self::First => 0,
            Self::Last => count,
        }
    }
}

impl App {
    /// Returns the pages that the tools work on: the selected ones, or else the current one.
    pub(super) fn chosen_pages(&self) -> Vec<u32> {
        self.selected_pages.or_current(self.current_page())
    }

    /// Changes which pages are selected, and shows it.
    fn select_pages(&mut self, change: impl FnOnce(&mut PageSet)) {
        change(&mut self.selected_pages);
        self.show_edits();
        self.show();
    }

    /// Takes in a click on a thumbnail. While editing, Ctrl and Shift select pages.
    fn click_thumb(&mut self, page: u32, ctrl: bool, shift: bool) {
        self.marking.goes_on();
        let current = self.current_page();
        if self.is_arranging() && (ctrl || shift) {
            return self.select_pages(|selected| {
                if shift {
                    selected.extend(page, current);
                } else {
                    selected.toggle(page, current);
                }
            });
        }
        self.selected_pages.click(page);
        self.show_edits();
        self.jump_to_page(page);
    }

    /// Goes to a page, because somebody uses a program that reads the screen.
    pub(super) fn open_thumb(&mut self, page: u32) {
        self.click_thumb(page, false, false);
    }

    /// Notes which thumbnail the context menu is about.
    pub(super) fn point_at_thumb(&mut self, page: u32) {
        if self.is_arranging() {
            self.select_pages(|selected| selected.point_at(page));
        }
    }

    pub fn select_all_pages(&mut self) {
        if let Some(document) = self.document.as_ref().filter(|_| self.is_arranging()) {
            let count = document.viewer.sizes().len() as u32;
            self.select_pages(|selected| selected.select_all(count));
        }
    }

    /// Selects no page any more. Returns `false` if none was selected.
    pub(super) fn deselect_pages(&mut self) -> bool {
        let has_changed = self.selected_pages.clear();
        if has_changed {
            self.show_edits();
            self.show();
        }
        has_changed
    }

    /// Goes to a page with a key that has been pressed in the thumbnails. While editing, Shift
    /// selects all pages up to it, and with Ctrl the selection stays.
    pub(super) fn step_to_thumb(&mut self, page: u32, ctrl: bool, shift: bool) {
        if self.is_arranging() {
            let current = self.current_page();
            if shift {
                self.selected_pages.extend(page, current);
            } else if !ctrl {
                self.selected_pages.click(page);
            }
            self.show_edits();
        }
        self.go_to_page(page);
    }

    /// Carries out a key that selects pages instead of going to one. Returns `false` if it is
    /// none of these.
    pub(super) fn selection_key(&mut self, key: ListKey, ctrl: bool) -> bool {
        if !self.is_arranging() || !ctrl {
            return false;
        }
        match key {
            ListKey::Activate => {
                let current = self.current_page();
                self.select_pages(|selected| selected.toggle(current, current));
            }
            ListKey::All => self.select_all_pages(),
            _ => return false,
        }
        true
    }

    /// Deletes the selected pages, or the current one if none is selected.
    pub(super) fn delete_pages(&mut self) {
        if !self.may_arrange() {
            return;
        }
        let pages = self.chosen_pages();
        let count = self.document.as_ref().map_or(0, |d| d.viewer.sizes().len());
        if pages.len() == count {
            return self.notify("A document has to have at least one page");
        }
        let command = DeletePages::new(pages.iter().map(|&page| page as usize));
        if self
            .edit(|edits| edits.execute(Box::new(command)))
            .is_empty()
        {
            return;
        }
        // The key for it is easily pressed by mistake, and the pages need not have been in view.
        let deleted = match pages.len() {
            1 => "1 page deleted".into(),
            count => format!("{count} pages deleted"),
        };
        self.notify(&format!(
            "{deleted}. Ctrl+Z brings back what you have deleted"
        ));
    }

    /// Moves the selected pages, or the current one if none is selected.
    pub(super) fn move_pages(&mut self, way: Way) {
        if !self.may_arrange() {
            return;
        }
        let pages = self.chosen_pages();
        let count = self.document.as_ref().map_or(0, |d| d.viewer.sizes().len());
        self.move_to_gap(&pages, way.target(&pages, count));
        // The first one last, because it counts if not all of them fit into the list.
        let moved = self.chosen_pages();
        if let Some(document) = &self.document {
            for page in [moved.last(), moved.first()].into_iter().flatten() {
                self.sidebar.reveal_page(*page, &document.thumbs);
            }
        }
        self.show();
    }

    fn move_to_gap(&mut self, pages: &[u32], before: usize) {
        let command = MovePages::new(pages.iter().map(|&page| page as usize), before);
        self.edit(|edits| edits.execute(Box::new(command)));
    }

    /// Takes in that a button of the mouse goes down on the thumbnails.
    pub(super) fn press_thumbs(&mut self, at: (f32, f32)) {
        let page = self.thumb_at(at);
        self.drag = page.map(|page| PageDrag {
            page,
            press: at,
            at,
            is_moving: false,
            edge: EdgeScroll::in_list(at),
        });
    }

    /// Takes in where the mouse is while its button is held.
    pub(super) fn drag_thumbs(&mut self, at: (f32, f32)) {
        let is_arranging = self.is_arranging();
        let Some(drag) = &mut self.drag else { return };
        drag.at = at;
        if !drag.is_moving {
            let distance = (at.0 - drag.press.0).hypot(at.1 - drag.press.1);
            if !is_arranging || distance <= CLICK_DISTANCE {
                return;
            }
            drag.is_moving = true;
            // Whoever takes a page that is not selected means only that one.
            let page = drag.page;
            self.selected_pages.point_at(page);
            self.show_edits();
        }
        self.animate();
        self.show();
    }

    /// Takes in that the button goes up: moves the pages, or it was a click.
    pub(super) fn release_thumbs(&mut self, at: (f32, f32), ctrl: bool, shift: bool) {
        self.drag_thumbs(at);
        let target = self.drop_gap();
        let Some(drag) = self.drag.take() else { return };
        self.animate();
        if !drag.is_moving {
            if self.thumb_at(at) == Some(drag.page) {
                self.click_thumb(drag.page, ctrl, shift);
            }
            return;
        }
        if let Some(gap) = target {
            let pages = self.chosen_pages();
            self.move_to_gap(&pages, gap.before as usize);
        }
        self.show();
    }

    /// Leaves the pages that are being moved where they are. Returns `false` if there are none.
    pub(super) fn cancel_drag(&mut self) -> bool {
        let was_moving = self.drag.take().is_some_and(|drag| drag.is_moving);
        if was_moving {
            self.animate();
            self.show();
        }
        was_moving
    }

    /// Returns the device pixel of the whole list of thumbnails at a position in its view.
    fn in_list(&self, at: (f32, f32)) -> (f64, f64) {
        let pixels = |position: f32| f64::from(position * self.view.scale);
        (pixels(at.0), pixels(at.1) + self.sidebar.thumb_offset())
    }

    pub(super) fn thumb_at(&self, at: (f32, f32)) -> Option<u32> {
        let (x, y) = self.in_list(at);
        self.document.as_ref()?.thumbs.page_at(x, y)
    }

    /// Returns where the pages that are being moved go when the button goes up now, or `None` if
    /// they stay where they are.
    fn drop_gap(&self) -> Option<Gap> {
        let drag = self.drag.as_ref().filter(|drag| drag.is_moving)?;
        let (x, y) = self.in_list(drag.at);
        let gap = self.document.as_ref()?.thumbs.gap_at(x, y)?;
        let pages = self.selected_pages.or_current(drag.page);
        let pages = pages.into_iter().map(|page| page as usize);
        let command = MovePages::new(pages, gap.before as usize);
        command.has_effect().then_some(gap)
    }

    /// Returns what the list shows of the pages that are being moved.
    pub(super) fn dragged(&self) -> Option<Dragged> {
        self.drag.as_ref().filter(|drag| drag.is_moving)?;
        Some(Dragged {
            mark: self.drop_gap().map(|gap| gap.mark),
        })
    }

    fn drag_speed(&self) -> f32 {
        let view = self.sidebar.view();
        let logical = |size: f64| size as f32 / self.view.scale;
        let size = (logical(view.width), logical(view.height));
        let drag = self.drag.as_ref().filter(|drag| drag.is_moving);
        drag.map_or(0.0, |drag| drag.edge.speed(drag.at, size).1)
    }

    /// Returns whether the list scrolls because pages are being moved past one of its edges.
    pub(super) fn drags_past_edge(&self) -> bool {
        self.drag_speed() != 0.0
    }

    /// Scrolls the list on for that.
    pub(super) fn drag_on(&mut self, elapsed: Duration) {
        let (speed, scale) = (self.drag_speed(), self.view.scale);
        let Some(drag) = self.drag.as_mut().filter(|_| speed != 0.0) else {
            return;
        };
        let (_, distance) = drag.edge.advance((0.0, speed), scale, elapsed);
        if distance != 0.0 {
            self.scroll_list(distance, false);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys_move_pages_by_one_place_or_all_the_way() {
        let target = |way: Way, pages: &[u32]| way.target(pages, 9);
        assert_eq!((target(Way::Up, &[4]), target(Way::Down, &[4])), (3, 6));
        assert_eq!((target(Way::Up, &[0]), target(Way::Down, &[8])), (0, 10));
        // Those that do not follow each other come together.
        assert_eq!(target(Way::Up, &[3, 5]), 2);
        assert_eq!(target(Way::Down, &[3, 5]), 7);
        assert_eq!((target(Way::First, &[4]), target(Way::Last, &[4])), (0, 9));
    }
}
