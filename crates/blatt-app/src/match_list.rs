//! The list of all matches in the sidebar.
//!
//! A letter can occur a million times. So nothing here goes through the matches: rows and
//! matches are translated into each other by [`Search`], and only the rows in view exist.

use std::ops::Range;
use std::rc::Rc;

use blatt_text::MatchedText;
use slint::VecModel;

use crate::keys::ListKey;
use crate::labels::Labels;
use crate::list::{Extent, ListScroll};
use crate::near_pages::NearPages;
use crate::page_map::Moves;
use crate::rows::{self, Change};
use crate::search::{Hit, Search};
use crate::sidebar::{origin, position_in};
use crate::snippet::Snippet;
use crate::{MainWindow, MatchRow};

/// Height of a row in logical pixels, for two lines of text.
const ROW: f64 = 46.0;
/// Font size in the list and the part of a row that is no text, in logical pixels; the same as
/// in `sidebar.slint`.
const FONT: f64 = 13.0;
const MARGINS: f64 = 46.0;
/// Memory for the text of the pages that have rows in view or near it, about 150 of the
/// densest pages of a printed budget.
const LIMIT: usize = 4 << 20;

/// State of the list in the window.
pub struct MatchList {
    /// Number of the search whose matches are shown.
    search: Option<u64>,
    pub scroll: ListScroll,
    /// Match the keyboard is on.
    cursor: Option<Hit>,
    /// Match the mouse is on.
    pointed: Option<Hit>,
    /// The current match when the list was shown last.
    current: Option<Hit>,
    /// The matches of the rows in the window, and the number of the first one.
    hits: Vec<Hit>,
    first: usize,
    model: Rc<VecModel<MatchRow>>,
    texts: NearPages<MatchedText>,
    /// Pages whose text is missing, most urgent first.
    wanted: Vec<u32>,
    /// Whether these are others than the ones asked for.
    asks: bool,
}

/// Size of the list in device pixels, and device pixels per logical pixel.
#[derive(Debug, Clone, Copy)]
pub struct View {
    pub width: f64,
    pub height: f64,
    pub scale: f64,
}

impl View {
    fn row_height(self) -> f64 {
        (ROW * self.scale).round()
    }
}

impl MatchList {
    /// Creates the model and hands it to the window.
    pub fn new(ui: &MainWindow) -> Self {
        let model: Rc<VecModel<MatchRow>> = Rc::default();
        ui.set_match_rows(Rc::clone(&model).into());
        Self::with_model(model)
    }

    fn with_model(model: Rc<VecModel<MatchRow>>) -> Self {
        Self {
            search: None,
            scroll: ListScroll::default(),
            cursor: None,
            pointed: None,
            current: None,
            hits: Vec::new(),
            first: 0,
            model,
            texts: NearPages::new(LIMIT),
            wanted: Vec::new(),
            asks: false,
        }
    }

    /// Forgets everything about the previous search.
    pub fn clear(&mut self) {
        self.model.clear();
        *self = Self::with_model(Rc::clone(&self.model));
    }

    /// Returns how long the list is.
    pub fn extent(search: Option<&Search>, view: View) -> Extent {
        Extent {
            content: search.map_or(0, Search::total) as f64 * view.row_height(),
            view: view.height,
        }
    }

    /// Makes up for matches that have come in above the rows in view.
    ///
    /// Pages are searched in no particular order. The row under the mouse stays where it is,
    /// or else the first one. Has to come before anything that scrolls.
    pub fn catch_up(&mut self, search: Option<&Search>, view: View) {
        let id = search.map(|s| s.id);
        if id != self.search {
            self.clear();
            self.search = id;
        }
        let Some(search) = search else { return };
        let pointed = self
            .pointed
            .and_then(|hit| self.hits.binary_search(&hit).ok());
        let row = pointed.unwrap_or(0);
        if let Some(&hit) = self.hits.get(row) {
            let moved = search.row_of(hit).saturating_sub(self.first + row);
            if moved > 0 {
                self.first += moved;
                self.scroll.shift(moved as f64 * view.row_height());
            }
        }
    }

    /// Goes along with the pages to where an edit has moved them, and with it `search` already.
    ///
    /// The row under the mouse stays where it is, or else the first one that is left.
    pub fn rearrange(&mut self, moves: &Moves, search: Option<&Search>, view: View) {
        let moved = |hit: Hit| moves.to(hit.page).map(|page| Hit { page, ..hit });
        self.texts.rearrange(moves);
        if let Some(search) = search.filter(|search| Some(search.id) == self.search) {
            let pointed = self
                .pointed
                .and_then(|hit| self.hits.binary_search(&hit).ok());
            let mut rows = pointed.into_iter().chain(0..self.hits.len());
            if let Some((row, hit)) = rows.find_map(|row| Some((row, moved(self.hits[row])?))) {
                let distance = search.row_of(hit) as f64 - (self.first + row) as f64;
                self.scroll.shift(distance * view.row_height());
            }
        }
        for hit in [&mut self.cursor, &mut self.pointed, &mut self.current] {
            *hit = hit.and_then(moved);
        }
        self.hits.clear();
        self.model.clear();
        self.wanted.clear();
    }

    /// Notes that the mouse has come to a row of the window, or has left it.
    pub fn point(&mut self, row: i32, is_there: bool) {
        let hit = self.hit_in_window(row);
        if is_there {
            self.pointed = hit;
        } else if self.pointed == hit {
            self.pointed = None;
        }
    }

    /// Returns the match that the window shows as number `row` of the list.
    ///
    /// The list may have grown since.
    pub fn hit_in_window(&self, row: i32) -> Option<Hit> {
        let row = usize::try_from(row).ok()?.checked_sub(self.first)?;
        self.hits.get(row).copied()
    }

    /// Scrolls to a match just far enough to show its row and `margin` rows around it.
    pub fn reveal(&mut self, hit: Hit, margin: f64, search: &Search, view: View) {
        let height = view.row_height();
        let top = search.row_of(hit) as f64 * height;
        let extent = Self::extent(Some(search), view);
        self.scroll
            .reveal(top, top + height, margin * height, extent);
    }

    /// Makes `hit` the current match without moving more than its own row into view.
    pub fn choose(&mut self, hit: Hit, search: &Search, view: View) {
        self.current = Some(hit);
        self.cursor = None;
        self.reveal(hit, 0.0, search, view);
    }

    /// Shows the current match again, even if the user has scrolled away from it.
    pub fn follow(&mut self) {
        self.current = None;
    }

    /// Carries out a key press. Returns the match to go to, if any.
    pub fn key(&mut self, key: ListKey, search: &Search, view: View) -> Option<Hit> {
        self.catch_up(Some(search), view);
        let last = search.total().checked_sub(1)?;
        let row = self
            .cursor
            .or(search.current())
            .map(|hit| search.row_of(hit));
        // One row less than fit, to find one's way.
        let page = ((view.height / view.row_height()) as usize).max(2) - 1;
        let next = match (key, row) {
            (ListKey::Activate, row) => return search.hit_at(row?),
            (ListKey::Left | ListKey::Right | ListKey::All, _) => return None,
            (ListKey::First, _) | (_, None) => 0,
            (ListKey::Last, _) => last,
            (ListKey::Up, Some(row)) => row.saturating_sub(1),
            (ListKey::Down, Some(row)) => row + 1,
            (ListKey::PageUp, Some(row)) => row.saturating_sub(page),
            (ListKey::PageDown, Some(row)) => row + page,
        };
        self.cursor = search.hit_at(next.min(last));
        if let Some(hit) = self.cursor {
            self.reveal(hit, 1.0, search, view);
        }
        None
    }

    /// Takes in the text of a page. Returns whether it belongs to the matches shown.
    pub fn text_arrived(&mut self, search: u64, page: u32, text: MatchedText) -> bool {
        if self.search != Some(search) {
            return false;
        }
        let size = text.size();
        let in_view = match self.hits[..] {
            [first, .., last] => first.page..last.page + 1,
            [only] => only.page..only.page + 1,
            [] => 0..0,
        };
        self.texts.insert(page, text, size, in_view);
        // The list no longer says what is missing.
        self.wanted.retain(|&p| p != page);
        true
    }

    /// Returns the pages whose text is missing, most urgent first, if they are others than
    /// the last time.
    pub fn wanted(&mut self) -> Option<&[u32]> {
        std::mem::take(&mut self.asks).then_some(&self.wanted)
    }

    /// Brings the list in the window in line with the search.
    pub fn show(&mut self, ui: &MainWindow, search: Option<&Search>, labels: &Labels, view: View) {
        let Some(search) = search else {
            self.clear();
            ui.set_match_count(0);
            return;
        };
        let rows = self.update(search, labels, view);
        let row_of = |hit: Option<Hit>| hit.map(|hit| search.row_of(hit));
        let cursor = row_of(self.cursor.or(self.current));
        ui.set_match_count(search.total() as i32);
        ui.set_match_row_height(view.row_height() as f32);
        ui.set_current_match(row_of(self.current).map_or(-1, |row| row as i32));
        ui.set_match_cursor(cursor.map_or(-1, |row| row as i32));
        ui.set_match_cursor_row(position_in(rows, cursor));
    }

    /// Brings rows and scroll position in line with the search. Returns the rows in view.
    fn update(&mut self, search: &Search, labels: &Labels, view: View) -> Range<usize> {
        self.catch_up(Some(search), view);
        let current = search.current();
        if current != self.current {
            self.current = current;
            self.cursor = None;
            if let Some(hit) = current {
                self.reveal(hit, 1.0, search, view);
            }
        }
        self.scroll.fit(Self::extent(Some(search), view));
        let rows = self.show_rows(search, labels, view);
        let missing = self.missing(search, rows.clone());
        if missing != self.wanted {
            self.wanted = missing;
            self.asks = true;
        }
        rows
    }

    /// Returns the rows in view.
    fn show_rows(&mut self, search: &Search, labels: &Labels, view: View) -> Range<usize> {
        let (offset, height) = (self.scroll.offset(), view.row_height());
        let total = search.total();
        let first = ((offset / height) as usize).min(total);
        let end = (((offset + view.height) / height).ceil() as usize).clamp(first, total);
        let hits: Vec<Hit> = (first..end).map_while(|row| search.hit_at(row)).collect();
        let texts = &self.texts;
        let make = |row: usize| {
            let hit = hits[row];
            let page = labels.of(hit.page);
            let snippet = texts.get(hit.page).and_then(|text| {
                let label = page.chars().count() as f64 * 0.55;
                let line = (view.width / view.scale - MARGINS) / FONT - label;
                Some(Snippet::new(
                    text.text(),
                    text.range(hit.index)?,
                    line as f32,
                ))
            });
            let snippet = snippet.unwrap_or_default();
            MatchRow {
                row: (first + row) as i32,
                top: ((first + row) as f64 * height - origin(offset)) as f32,
                page: page.into(),
                before: snippet.before.into(),
                hit: snippet.hit.into(),
                after: snippet.after.into(),
            }
        };
        rows::sync(&mut self.hits, &hits, |change| match change {
            Change::Remove(row) => {
                self.model.remove(row);
            }
            Change::Insert(row, _) => self.model.insert(row, make(row)),
        });
        for row in 0..hits.len() {
            rows::update(&*self.model, row, make(row));
        }
        self.first = first;
        first..end
    }

    /// Returns the pages of these rows and of as many around them whose text is not there.
    fn missing(&self, search: &Search, rows: Range<usize>) -> Vec<u32> {
        let count = rows.len();
        let mut out = Vec::new();
        let mut add = |rows: Range<usize>| {
            for page in rows
                .filter_map(|row| search.hit_at(row))
                .map(|hit| hit.page)
            {
                if self.texts.get(page).is_none() && !out.contains(&page) {
                    out.push(page);
                }
            }
        };
        add(rows.clone());
        // Otherwise pages would go to make room for others, and be asked for again.
        if self.texts.has_room() {
            add(rows.end..rows.end + count);
            add(rows.start.saturating_sub(count)..rows.start);
        }
        out
    }

    /// Returns the matches in view.
    #[cfg(feature = "bench")]
    pub fn hits(&self) -> &[Hit] {
        &self.hits
    }

    /// Returns whether a row in view has no text yet.
    #[cfg(feature = "bench")]
    pub fn is_waiting(&self) -> bool {
        self.hits
            .iter()
            .any(|hit| self.texts.get(hit.page).is_none())
    }

    /// Returns the memory that the text of the rows takes, in bytes.
    #[cfg(feature = "bench")]
    pub fn size(&self) -> usize {
        self.texts.size()
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use blatt_doc::Pages;
    use blatt_text::Rect;

    use super::*;
    use crate::page_map::tests::{delete, edit, move_to, unchanged};
    use crate::search::{Anchor, PageResult};

    /// Six rows and a half are in view.
    const VIEW: View = View {
        width: 240.0,
        height: 6.5 * ROW,
        scale: 1.0,
    };

    fn hit(page: u32, index: usize) -> Hit {
        Hit { page, index }
    }

    fn add(search: &mut Search, page: u32, count: usize) {
        let line = Rect {
            y1: 10.0,
            ..Rect::default()
        };
        let matches = (0..count).map(|_| vec![line]).collect();
        let result = PageResult {
            matches,
            has_text: true,
            is_garbled: false,
        };
        search.add(page, result);
    }

    fn search(id: u64, counts: &[(u32, usize)]) -> Search {
        let mut out = Search::new(id, Arc::new(unchanged(20)), Anchor::default());
        for &(page, count) in counts {
            add(&mut out, page, count);
        }
        out
    }

    fn list() -> MatchList {
        MatchList::with_model(Rc::default())
    }

    /// Brings the list in line and returns the numbers of the rows in view.
    fn show(list: &mut MatchList, search: &Search) -> Range<usize> {
        list.update(search, &Labels::default(), VIEW)
    }

    /// Returns how far below the upper edge a match is, in rows.
    fn place(list: &MatchList, search: &Search, hit: Hit) -> f64 {
        search.row_of(hit) as f64 - list.scroll.offset() / ROW
    }

    #[test]
    fn rows_stay_in_place_when_matches_come_in_above() {
        let mut s = search(1, &[(9, 30)]);
        let mut l = list();
        assert_eq!(show(&mut l, &s), 0..7);
        add(&mut s, 3, 5);
        assert_eq!(show(&mut l, &s), 5..12);
        assert_eq!(l.hits[0], hit(9, 0));
        // Below the view nothing changes.
        add(&mut s, 12, 100);
        assert_eq!(show(&mut l, &s), 5..12);
        // Scrolling in the same frame counts from the new rows.
        add(&mut s, 0, 2);
        l.catch_up(Some(&s), VIEW);
        l.scroll
            .scroll_by(-ROW, MatchList::extent(Some(&s), VIEW), false);
        assert_eq!(show(&mut l, &s), 6..13);
    }

    #[test]
    fn the_row_under_the_mouse_stays_in_place() {
        let mut s = search(1, &[(1, 10), (9, 30)]);
        let mut l = list();
        l.scroll
            .scroll_to(7.0 * ROW, MatchList::extent(Some(&s), VIEW), false);
        l.search = Some(1);
        assert_eq!(show(&mut l, &s), 7..14);
        l.point(11, true);
        assert_eq!(l.pointed, Some(hit(9, 1)));
        let before = place(&l, &s, hit(9, 1));
        add(&mut s, 5, 3);
        show(&mut l, &s);
        assert_eq!(place(&l, &s, hit(9, 1)), before);
        // The mouse goes on to another row; it does not matter which report comes first.
        let row = |hit: Hit| s.row_of(hit) as i32;
        l.point(row(hit(9, 2)), true);
        l.point(row(hit(9, 1)), false);
        assert_eq!(l.pointed, Some(hit(9, 2)));
        l.point(row(hit(9, 2)), false);
        assert_eq!(l.pointed, None);
    }

    #[test]
    fn rows_stay_in_place_when_pages_go() {
        let mut s = search(1, &[(1, 10), (3, 4), (9, 30)]);
        let mut l = list();
        l.scroll
            .scroll_to(20.0 * ROW, MatchList::extent(Some(&s), VIEW), false);
        l.search = Some(1);
        assert_eq!(show(&mut l, &s), 20..27);
        assert_eq!(l.hits[0], hit(9, 6));
        let mut pages = Pages::from_count(20);
        let mut change = |l: &mut MatchList, command| {
            let (map, moves) = edit(&mut pages, 20, command);
            s.rearrange(Arc::new(map), &moves);
            l.rearrange(&moves, Some(&s), VIEW);
            (show(l, &s), l.hits[0])
        };
        assert_eq!(change(&mut l, delete(&[0, 1])), (10..17, hit(7, 6)));
        // The page with four matches above it goes to the end.
        assert_eq!(change(&mut l, move_to(&[1], 18)), (6..13, hit(6, 6)));
        // Now the page is gone, and so are all rows in view.
        assert_eq!(change(&mut l, delete(&[6])), (0..4, hit(16, 0)));
    }

    #[test]
    fn a_click_means_the_match_that_was_shown() {
        let mut s = search(1, &[(9, 30)]);
        let mut l = list();
        show(&mut l, &s);
        add(&mut s, 3, 5);
        assert_eq!(l.hit_in_window(2), Some(hit(9, 2)));
        assert_eq!((l.hit_in_window(-1), l.hit_in_window(7)), (None, None));
    }

    #[test]
    fn the_list_follows_the_current_match_no_further_than_necessary() {
        let mut s = search(1, &[(0, 30)]);
        s.settle();
        let mut l = list();
        assert_eq!(show(&mut l, &s), 0..7);
        s.step(3);
        s.settle();
        assert_eq!(show(&mut l, &s), 0..7);
        s.step(10);
        s.settle();
        show(&mut l, &s);
        // One more row is in view below it.
        assert_eq!(place(&l, &s, hit(0, 13)), 4.5);
        // It does not come back by itself after the user has scrolled away.
        l.scroll
            .scroll_to(0.0, MatchList::extent(Some(&s), VIEW), false);
        assert_eq!(show(&mut l, &s), 0..7);
        l.follow();
        show(&mut l, &s);
        assert_eq!(place(&l, &s, hit(0, 13)), 4.5);
        // A row that has been clicked stays where it is, unless some of it is out of view.
        for (index, expected) in [(9, 0.5), (8, 0.0)] {
            let clicked = hit(0, index);
            s.select(clicked);
            l.choose(clicked, &s, VIEW);
            show(&mut l, &s);
            assert_eq!(place(&l, &s, clicked), expected);
        }
    }

    #[test]
    fn keys_move_through_the_whole_list() {
        let mut s = search(1, &[(0, 10), (2, 10)]);
        s.settle();
        let mut l = list();
        show(&mut l, &s);
        let mut press = |key| {
            let goal = l.key(key, &s, VIEW);
            show(&mut l, &s);
            (goal, l.cursor)
        };
        assert_eq!(press(ListKey::Down), (None, Some(hit(0, 1))));
        assert_eq!(press(ListKey::PageDown), (None, Some(hit(0, 6))));
        assert_eq!(press(ListKey::PageDown), (None, Some(hit(2, 1))));
        assert_eq!(press(ListKey::Up), (None, Some(hit(2, 0))));
        assert_eq!(press(ListKey::Activate).0, Some(hit(2, 0)));
        assert_eq!(press(ListKey::Last), (None, Some(hit(2, 9))));
        assert_eq!(press(ListKey::Down), (None, Some(hit(2, 9))));
        assert_eq!(press(ListKey::Right), (None, Some(hit(2, 9))));
        assert_eq!(press(ListKey::First), (None, Some(hit(0, 0))));
        assert_eq!(press(ListKey::PageUp), (None, Some(hit(0, 0))));
        assert_eq!(l.key(ListKey::Down, &search(2, &[]), VIEW), None);
    }

    #[test]
    fn text_is_asked_for_once_and_only_near_the_view() {
        let every_page: Vec<(u32, usize)> = (0..20).map(|page| (page, 1)).collect();
        let s = search(1, &every_page);
        let mut l = list();
        show(&mut l, &s);
        assert_eq!(l.wanted(), Some(&(0..14).collect::<Vec<u32>>()[..]));
        show(&mut l, &s);
        assert_eq!(l.wanted(), None);
        assert!(l.text_arrived(1, 0, MatchedText::default()));
        show(&mut l, &s);
        assert_eq!(l.wanted(), None);
        l.scroll
            .scroll_to(1e9, MatchList::extent(Some(&s), VIEW), false);
        show(&mut l, &s);
        assert_eq!(l.wanted().unwrap()[..7], [13, 14, 15, 16, 17, 18, 19]);
    }

    #[test]
    fn a_new_search_starts_with_an_empty_list() {
        let old = search(1, &[(0, 30)]);
        let mut l = list();
        show(&mut l, &old);
        l.scroll
            .scroll_to(1e9, MatchList::extent(Some(&old), VIEW), false);
        show(&mut l, &old);
        l.text_arrived(1, 0, MatchedText::default());
        let new = search(2, &[(0, 30)]);
        assert_eq!(show(&mut l, &new), 0..7);
        // What was read for the last search is of no use, whenever it arrives.
        assert!(l.texts.get(0).is_none());
        assert!(!l.text_arrived(1, 0, MatchedText::default()));
        assert!(l.texts.get(0).is_none());
    }
}
