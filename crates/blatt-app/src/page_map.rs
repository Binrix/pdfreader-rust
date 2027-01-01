//! Which page of the window is which page of the opened file.
//!
//! The user can move and delete pages, and bring them back. Everything about the view counts the
//! pages as the window shows them: layout, thumbnails, selected text, matches in view. Everything
//! that is read from the opened file counts them as that has them: text, links, outline, labels.
//! It is translated with a [`PageMap`] when it arrives or when it is used. What the window
//! remembers about its pages goes along with an edit through [`Moves`].

use std::cmp::Reverse;

use blatt_doc::Pages;

/// Translates between pages of the window and those of the opened file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PageMap {
    /// The page of the file for each one of the window.
    in_file: Vec<u32>,
    /// The page of the window for each one of the file, or `None` if it has been deleted.
    shown: Vec<Option<u32>>,
}

impl PageMap {
    /// Describes `pages` of a file that has `count` pages.
    pub fn new(pages: &Pages, count: usize) -> Self {
        let in_file: Vec<u32> = pages.iter().map(|page| page.source).collect();
        let mut shown = vec![None; count];
        for (page, &source) in (0..).zip(&in_file) {
            if let Some(place) = shown.get_mut(source as usize) {
                *place = Some(page);
            }
        }
        Self { in_file, shown }
    }

    /// Returns the number of pages in the window.
    pub fn len(&self) -> usize {
        self.in_file.len()
    }

    /// Returns the number of pages in the file.
    pub fn file_len(&self) -> usize {
        self.shown.len()
    }

    /// Returns which page of the file a page of the window is, if there is one.
    pub fn in_file(&self, page: u32) -> Option<u32> {
        self.in_file.get(page as usize).copied()
    }

    /// Returns where the window shows a page of the file, or `None` if it has been deleted.
    pub fn shown(&self, source: u32) -> Option<u32> {
        self.shown.get(source as usize).copied().flatten()
    }

    /// Returns all pages of the file: first those of the window, from `start` on and then from
    /// its beginning, and at last the deleted ones, which can come back.
    pub fn pages_from(&self, start: u32) -> Vec<u32> {
        let start = (start as usize).min(self.in_file.len());
        let (before, after) = self.in_file.split_at(start);
        let deleted = (0..).zip(&self.shown).filter(|(_, page)| page.is_none());
        let deleted = deleted.map(|(source, _)| source);
        let shown = after.iter().chain(before).copied();
        shown.chain(deleted).collect()
    }
}

/// Where the pages of the window have gone with an edit.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Moves {
    /// The new place of each page that was there, or `None` if it has been deleted.
    to: Vec<Option<u32>>,
    /// The old place of each page that is there now, or `None` if it has come back.
    from: Vec<Option<u32>>,
}

impl Moves {
    /// Compares the pages before and after an edit. Returns `None` if all are where they were.
    pub fn between(before: &Pages, after: &Pages) -> Option<Self> {
        let sources = |pages: &Pages| -> Vec<u32> { pages.iter().map(|p| p.source).collect() };
        let (old, new) = (sources(before), sources(after));
        if old == new {
            return None;
        }
        let count = old
            .iter()
            .chain(&new)
            .max()
            .map_or(0, |&last| last as usize + 1);
        let places = |pages: &Pages| PageMap::new(pages, count);
        let (was, is) = (places(before), places(after));
        Some(Self {
            to: old.iter().map(|&source| is.shown(source)).collect(),
            from: new.iter().map(|&source| was.shown(source)).collect(),
        })
    }

    /// Returns the new place of a page, or `None` if it has been deleted.
    pub fn to(&self, page: u32) -> Option<u32> {
        self.to.get(page as usize).copied().flatten()
    }

    /// Returns where a page was, or `None` if it has come back.
    pub fn origin(&self, page: u32) -> Option<u32> {
        self.from.get(page as usize).copied().flatten()
    }

    /// Returns the old places of all pages that are there now.
    pub fn origins(&self) -> &[Option<u32>] {
        &self.from
    }

    /// Returns the new place of a page, or of the one that has taken its place: the next one that
    /// is left, or else the last.
    pub fn nearest(&self, page: u32) -> u32 {
        let after = self.to.iter().skip(page as usize);
        let before = self.to.iter().take(page as usize).rev();
        after.chain(before).copied().flatten().next().unwrap_or(0)
    }

    /// Returns the places that show another page than before, in ascending order.
    pub fn changed(&self) -> impl Iterator<Item = u32> + '_ {
        let places = (0..).zip(&self.from);
        places
            .filter(|(page, from)| **from != Some(*page))
            .map(|(page, _)| page)
    }

    /// Returns the pages that the edit is about, in ascending order: those that have come back,
    /// or else those that have been moved, or the one that has taken the place of deleted ones.
    pub fn subjects(&self) -> Vec<u32> {
        let pages = || (0..).zip(&self.from);
        let returned: Vec<u32> = pages()
            .filter(|(_, from)| from.is_none())
            .map(|(page, _)| page)
            .collect();
        if !returned.is_empty() {
            return returned;
        }
        if let Some(deleted) = (0..).zip(&self.to).find(|(_, to)| to.is_none()) {
            return vec![self.nearest(deleted.0)];
        }
        // Whoever moves one page past ten others has moved that one, although all have a new place.
        let distance =
            |(page, from): &(u32, &Option<u32>)| from.map_or(0, |from| from.abs_diff(*page));
        let moved = pages().filter(|page| distance(page) > 0);
        let mut moved: Vec<(u32, u32)> = moved.map(|page| (page.0, distance(&page))).collect();
        moved.sort_unstable_by_key(|&(page, distance)| (Reverse(distance), page));
        let farthest = moved.first().map_or(0, |(_, distance)| *distance);
        moved.retain(|(_, distance)| *distance == farthest);
        moved.into_iter().map(|(page, _)| page).collect()
    }
}

#[cfg(test)]
pub mod tests {
    use blatt_doc::{Command, DeletePages, MovePages};

    use super::*;

    /// Carries out a command on the pages of a file that has `count` of them. Returns the result,
    /// and what has moved.
    pub fn edit(
        pages: &mut Pages,
        count: u32,
        mut command: Box<dyn Command<Pages>>,
    ) -> (PageMap, Moves) {
        let before = pages.clone();
        assert!(command.apply(pages));
        let moves = Moves::between(&before, pages).expect("nothing has moved");
        (PageMap::new(pages, count as usize), moves)
    }

    /// Carries out commands on a file of `count` pages. Returns the result, and what the last one
    /// has moved.
    pub fn after(count: u32, commands: Vec<Box<dyn Command<Pages>>>) -> (PageMap, Moves) {
        let mut pages = Pages::from_count(count);
        let results = commands.into_iter().map(|c| edit(&mut pages, count, c));
        results.last().expect("no command")
    }

    /// Returns the way back.
    pub fn back(moves: &Moves) -> Moves {
        Moves {
            to: moves.from.clone(),
            from: moves.to.clone(),
        }
    }

    pub fn delete<S: AsMut<Pages>>(pages: &[usize]) -> Box<dyn Command<S>> {
        Box::new(DeletePages::new(pages.iter().copied()))
    }

    pub fn move_to<S: AsMut<Pages>>(pages: &[usize], before: usize) -> Box<dyn Command<S>> {
        Box::new(MovePages::new(pages.iter().copied(), before))
    }

    /// The pages of a file that nobody has changed.
    pub fn unchanged(count: u32) -> PageMap {
        PageMap::new(&Pages::from_count(count), count as usize)
    }

    #[test]
    fn both_ways_undo_each_other() {
        let (map, _) = after(5, vec![move_to(&[0], 5), delete(&[1])]);
        // The file has 0 to 4, and the window 1, 3, 4, 0.
        assert_eq!((map.len(), map.file_len()), (4, 5));
        let in_file: Vec<_> = (0..5).map(|page| map.in_file(page)).collect();
        assert_eq!(in_file, [Some(1), Some(3), Some(4), Some(0), None]);
        for page in 0..4 {
            assert_eq!(map.shown(map.in_file(page).unwrap()), Some(page));
        }
        assert_eq!((map.shown(2), map.shown(9)), (None, None));
    }

    #[test]
    fn a_search_goes_through_the_window_and_then_through_the_rest() {
        let (map, _) = after(5, vec![move_to(&[0], 5), delete(&[1])]);
        assert_eq!(map.pages_from(2), [4, 0, 1, 3, 2]);
        assert_eq!(map.pages_from(0), [1, 3, 4, 0, 2]);
        assert_eq!(map.pages_from(99), [1, 3, 4, 0, 2]);
        assert_eq!(unchanged(3).pages_from(1), [1, 2, 0]);
    }

    #[test]
    fn moves_tell_where_each_page_has_gone() {
        let (_, moves) = after(5, vec![delete(&[1, 4])]);
        let to: Vec<_> = (0..6).map(|page| moves.to(page)).collect();
        assert_eq!(to, [Some(0), None, Some(1), Some(2), None, None]);
        assert_eq!(moves.origins(), [Some(0), Some(2), Some(3)]);
        assert_eq!(moves.changed().collect::<Vec<_>>(), [1, 2]);
        let nearest: Vec<_> = (0..5).map(|page| moves.nearest(page)).collect();
        assert_eq!(nearest, [0, 1, 1, 2, 2]);
        let back = back(&moves);
        assert_eq!(back.origin(1), None);
        assert_eq!(back.to(2), Some(3));
        assert_eq!(back.changed().collect::<Vec<_>>(), [1, 2, 3, 4]);
        let pages = Pages::from_count(3);
        assert_eq!(Moves::between(&pages, &pages), None);
    }

    #[test]
    fn an_edit_is_about_the_pages_that_the_user_has_chosen() {
        let subjects = |commands| after(9, commands).1.subjects();
        assert_eq!(subjects(vec![move_to(&[1], 7)]), [6]);
        assert_eq!(subjects(vec![move_to(&[7, 8], 2)]), [2, 3]);
        assert_eq!(subjects(vec![delete(&[3, 4])]), [3]);
        assert_eq!(subjects(vec![delete(&[7, 8])]), [6]);
        let (_, moves) = after(9, vec![delete(&[3, 6])]);
        assert_eq!(back(&moves).subjects(), [3, 6]);
        let (_, moves) = after(9, vec![move_to(&[1], 7)]);
        assert_eq!(back(&moves).subjects(), [1]);
    }
}
