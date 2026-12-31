//! What has been read of the pages in view, and of as many around them as fit.

use std::collections::BTreeMap;
use std::ops::{Range, RangeInclusive};

use crate::page_map::Moves;

/// Keeps something for each page near the view, up to a limit of memory.
pub struct NearPages<T> {
    /// With the bytes each takes.
    pages: BTreeMap<u32, (T, usize)>,
    /// Bytes taken.
    size: usize,
    limit: usize,
}

impl<T> NearPages<T> {
    /// Makes room for `limit` bytes.
    pub fn new(limit: usize) -> Self {
        Self {
            pages: BTreeMap::new(),
            size: 0,
            limit,
        }
    }

    /// Returns what is there for a page.
    pub fn get(&self, page: u32) -> Option<&T> {
        self.pages.get(&page).map(|(value, _)| value)
    }

    /// Returns what is there for the pages in `range`.
    pub fn in_range(&self, range: RangeInclusive<u32>) -> impl Iterator<Item = (u32, &T)> {
        let pages = self.pages.range(range);
        pages.map(|(&page, (value, _))| (page, value))
    }

    /// Keeps `value`, which takes `size` bytes, for a page.
    ///
    /// If there is too much, the pages farthest from those `in_view` go, but
    /// never these and never the new one: somebody has asked for it.
    pub fn insert(&mut self, page: u32, value: T, size: usize, in_view: Range<u32>) {
        self.size += size;
        if let Some((_, old)) = self.pages.insert(page, (value, size)) {
            self.size -= old;
        }
        let distance = |page: u32| {
            let after = (page + 1).saturating_sub(in_view.end);
            in_view.start.saturating_sub(page).max(after)
        };
        while self.size > self.limit {
            let others = self.pages.keys().copied().filter(|&p| p != page);
            let farthest = others.max_by_key(|&p| distance(p));
            let Some(farthest) = farthest.filter(|&p| distance(p) > 0) else {
                return;
            };
            if let Some((_, old)) = self.pages.remove(&farthest) {
                self.size -= old;
            }
        }
    }

    /// Goes along with the pages to where an edit has moved them, and forgets the deleted ones.
    pub fn rearrange(&mut self, moves: &Moves) {
        for (page, value) in std::mem::take(&mut self.pages) {
            match moves.to(page) {
                Some(page) => {
                    self.pages.insert(page, value);
                }
                None => self.size -= value.1,
            }
        }
    }

    /// Returns whether there is room for pages that are not in view.
    pub fn has_room(&self) -> bool {
        self.size < self.limit / 2
    }

    /// Returns the memory taken, in bytes.
    #[cfg(any(test, feature = "bench"))]
    pub fn size(&self) -> usize {
        self.size
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::page_map::tests::{after, delete, move_to};

    fn kept(pages: &NearPages<()>) -> Vec<u32> {
        pages.pages.keys().copied().collect()
    }

    #[test]
    fn pages_far_from_the_view_go_first() {
        let mut pages = NearPages::new(30);
        for page in [10, 11, 12] {
            pages.insert(page, (), 10, 10..12);
        }
        pages.insert(9, (), 10, 9..11);
        assert_eq!(kept(&pages), [9, 10, 11]);
        pages.insert(500, (), 10, 499..502);
        assert_eq!(kept(&pages), [10, 11, 500]);
        assert_eq!(pages.size(), 30);
        pages.insert(500, (), 10, 499..502);
        assert_eq!(pages.size(), 30);
    }

    #[test]
    fn what_has_been_read_goes_along_with_its_page() {
        let mut pages = NearPages::new(90);
        for page in 0..5 {
            pages.insert(page, page, 10, 0..5);
        }
        let read = |pages: &NearPages<u32>| -> Vec<Option<u32>> {
            (0..5).map(|page| pages.get(page).copied()).collect()
        };
        pages.rearrange(&after(5, vec![move_to(&[4], 1)]).1);
        assert_eq!(read(&pages), [0, 4, 1, 2, 3].map(Some));
        pages.rearrange(&after(5, vec![delete(&[1, 2])]).1);
        assert_eq!(read(&pages), [Some(0), Some(2), Some(3), None, None]);
        assert_eq!(pages.size(), 30);
    }

    #[test]
    fn pages_in_view_stay_even_past_the_limit() {
        let mut pages = NearPages::new(0);
        for page in 0..4 {
            pages.insert(page, (), 10, 0..4);
        }
        assert_eq!(kept(&pages), [0, 1, 2, 3]);
        pages.insert(4, (), 10, 3..5);
        assert_eq!(kept(&pages), [3, 4]);
        // The page where a selection begins, out of view before its text was there.
        pages.insert(90, (), 10, 3..5);
        assert_eq!(kept(&pages), [3, 4, 90]);
        assert!(!pages.has_room() && NearPages::<()>::new(9).has_room());
    }
}
