//! Which pages the user has selected in the thumbnails, to do something with all of them.
//!
//! It works like the files in a folder: Ctrl adds or removes a single one, Shift selects all up
//! to it. As long as nothing is selected, the page that the user is on is meant.

use std::collections::BTreeSet;

use crate::page_map::Moves;

/// The selected pages, counted from 0.
#[derive(Debug, Default)]
pub struct PageSet {
    pages: BTreeSet<u32>,
    /// The page that was clicked last, from which Shift selects.
    anchor: Option<u32>,
}

impl PageSet {
    /// Takes in a click without any key, which selects nothing but goes to the page.
    pub fn click(&mut self, page: u32) {
        self.pages.clear();
        self.anchor = Some(page);
    }

    /// Adds a page, or removes it if it is selected already. `current` is the page the user is on.
    pub fn toggle(&mut self, page: u32, current: u32) {
        // Whoever has just clicked on a page means it as well. One they have only scrolled to
        // would be a surprise.
        if self.pages.is_empty() && self.anchor == Some(current) {
            self.pages.insert(current);
        }
        if !self.pages.remove(&page) {
            self.pages.insert(page);
        }
        self.anchor = Some(page);
    }

    /// Selects all pages from the one that was clicked last, or from the `current` one, to `page`.
    pub fn extend(&mut self, page: u32, current: u32) {
        let anchor = *self.anchor.get_or_insert(current);
        self.pages = (anchor.min(page)..=anchor.max(page)).collect();
    }

    /// Selects a page on its own, unless it is one of those that are selected already.
    pub fn point_at(&mut self, page: u32) {
        if !self.pages.contains(&page) {
            self.pages = BTreeSet::from([page]);
            self.anchor = Some(page);
        }
    }

    /// Selects all of `count` pages.
    pub fn select_all(&mut self, count: u32) {
        self.pages = (0..count).collect();
    }

    /// Goes along with the pages to where an edit has moved them, and forgets the deleted ones.
    pub fn rearrange(&mut self, moves: &Moves) {
        self.pages = self.pages.iter().filter_map(|&p| moves.to(p)).collect();
        self.anchor = self.anchor.and_then(|page| moves.to(page));
    }

    /// Selects nothing. Returns `false` if nothing was selected.
    pub fn clear(&mut self) -> bool {
        self.anchor = None;
        let was_empty = self.pages.is_empty();
        self.pages.clear();
        !was_empty
    }

    pub fn contains(&self, page: u32) -> bool {
        self.pages.contains(&page)
    }

    /// Returns the number of selected pages.
    pub fn len(&self) -> usize {
        self.pages.len()
    }

    /// Returns the pages to work on: the selected ones, or else the `current` one.
    pub fn or_current(&self, current: u32) -> Vec<u32> {
        if self.pages.is_empty() {
            vec![current]
        } else {
            self.pages.iter().copied().collect()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::page_map::tests::{after, delete, move_to};

    #[test]
    fn without_a_selection_the_current_page_is_meant() {
        let mut set = PageSet::default();
        assert_eq!(set.or_current(4), [4]);
        set.click(7);
        assert_eq!((set.or_current(7), set.len()), (vec![7], 0));
        // After scrolling on, it is another one.
        assert_eq!(set.or_current(9), [9]);
    }

    #[test]
    fn single_pages_are_added_and_removed() {
        let mut set = PageSet::default();
        set.click(3);
        set.toggle(7, 3);
        set.toggle(5, 3);
        assert_eq!(set.or_current(3), [3, 5, 7]);
        set.toggle(3, 3);
        assert_eq!(set.or_current(3), [5, 7]);
        assert!(set.contains(5) && !set.contains(3));
        assert!(set.clear() && !set.clear());

        // The user has scrolled away from the page that was clicked.
        set.click(3);
        set.toggle(7, 5);
        assert_eq!(set.or_current(5), [7]);
    }

    #[test]
    fn shift_selects_from_the_last_click_on() {
        let mut set = PageSet::default();
        set.extend(5, 2);
        assert_eq!(set.or_current(2), [2, 3, 4, 5]);
        set.extend(1, 5);
        assert_eq!(set.or_current(5), [1, 2]);
        set.click(8);
        set.extend(6, 8);
        assert_eq!(set.or_current(8), [6, 7, 8]);
    }

    #[test]
    fn the_selection_goes_along_with_its_pages() {
        let mut set = PageSet::default();
        set.click(1);
        set.toggle(4, 1);
        set.rearrange(&after(6, vec![move_to(&[1, 4], 6)]).1);
        assert_eq!(set.or_current(0), [4, 5]);
        // From the one that was clicked last.
        set.extend(3, 0);
        assert_eq!(set.or_current(0), [3, 4, 5]);
        set.rearrange(&after(6, vec![delete(&[4, 5])]).1);
        assert_eq!(set.or_current(0), [3]);
        set.rearrange(&after(6, vec![delete(&[3])]).1);
        assert_eq!((set.len(), set.or_current(0)), (0, vec![0]));
    }

    #[test]
    fn the_context_menu_is_about_the_page_below_the_mouse() {
        let mut set = PageSet::default();
        set.select_all(4);
        set.point_at(2);
        assert_eq!(set.len(), 4);
        set.point_at(6);
        assert_eq!(set.or_current(0), [6]);
    }
}
