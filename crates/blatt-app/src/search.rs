//! State of a search: results as they arrive, the current match and moving between matches.
//!
//! Pages are searched from the current one onwards but by several threads, so
//! results can arrive in any order. Moving to a match therefore waits until
//! every page passed on the way is known.

use std::ops::Range;
use std::sync::Arc;

use blatt_text::Rect;

use crate::counts::Counts;
use crate::page_map::{Moves, PageMap};
use crate::turns::Turn;

/// The matches on one page, stored compactly: a letter can occur a million times.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct PageMatches {
    rects: Vec<Rect>,
    /// End of each match in `rects`.
    ends: Vec<u32>,
}

impl PageMatches {
    /// Returns the number of matches.
    pub fn len(&self) -> usize {
        self.ends.len()
    }

    /// Returns the areas of one match in points, one per line of text.
    pub fn match_rects(&self, index: usize) -> &[Rect] {
        &self.rects[self.match_range(index)]
    }

    /// Returns which of all [`rects`](Self::rects) belong to a match.
    pub fn match_range(&self, index: usize) -> Range<usize> {
        let end = |i: usize| self.ends.get(i).map_or(0, |&e| e as usize);
        let start = index.checked_sub(1).map_or(0, end);
        start..end(index).max(start)
    }

    /// Returns the areas of all matches in points.
    pub fn rects(&self) -> &[Rect] {
        &self.rects
    }
}

/// Collects the areas of each match.
impl<M: IntoIterator<Item = Rect>> FromIterator<M> for PageMatches {
    fn from_iter<I: IntoIterator<Item = M>>(matches: I) -> Self {
        let mut out = Self::default();
        for m in matches {
            let start = out.rects.len();
            out.rects.extend(m);
            // Without an area there is nothing to show or to jump to.
            if out.rects.len() > start {
                out.ends.push(out.rects.len() as u32);
            }
        }
        out.rects.shrink_to_fit();
        out.ends.shrink_to_fit();
        out
    }
}

/// What the search of one page brought.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct PageResult {
    pub matches: PageMatches,
    /// Whether the page has any text at all.
    pub has_text: bool,
    /// Whether most of its text cannot be read, though it is there to see.
    pub is_garbled: bool,
}

/// One match: its page in the window and its place among the matches there.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct Hit {
    pub page: u32,
    pub index: usize,
}

/// A place on a page, in points from its top.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Anchor {
    pub page: u32,
    pub y: f32,
    /// How the page was turned when that was its top.
    pub turn: Turn,
}

impl Anchor {
    /// The start of a page.
    pub fn at_start(page: u32) -> Self {
        Self {
            page,
            ..Self::default()
        }
    }

    /// Returns where this place is after an edit has moved the pages: if its own is gone, at the
    /// start of the next one.
    pub fn rearranged(self, moves: &Moves) -> Self {
        match moves.to(self.page) {
            Some(page) => Self { page, ..self },
            None => Self::at_start(moves.nearest(self.page)),
        }
    }
}

/// One search through a document.
#[derive(Debug)]
pub struct Search {
    /// Tells the results of this search from those of earlier ones.
    pub id: u64,
    anchor: Anchor,
    /// For all pages of the file, also those that have been deleted and can come back. `None`
    /// for pages not searched yet.
    results: Vec<Option<PageResult>>,
    map: Arc<PageMap>,
    /// How many pages of the window have been searched. What follows is about them as well.
    searched: usize,
    counts: Counts,
    has_text: bool,
    is_garbled: bool,
    unreadable: bool,
    current: Option<Hit>,
    /// Matches to move on (or back, if negative) as soon as the results allow it.
    steps: i64,
    /// Whether the user has gone on from the first match.
    stepped: bool,
}

enum Seek {
    Found(Hit),
    /// A page on the way has not been searched yet.
    Unknown,
    Nothing,
}

impl Search {
    /// Creates a search through the pages of `map`, whose first match is the first one at or
    /// below `anchor`.
    pub fn new(id: u64, map: Arc<PageMap>, anchor: Anchor) -> Self {
        Self {
            id,
            anchor,
            results: vec![None; map.file_len()],
            searched: 0,
            counts: Counts::new(map.len()),
            map,
            has_text: false,
            is_garbled: false,
            unreadable: false,
            current: None,
            steps: 0,
            stepped: false,
        }
    }

    /// Takes in the result for this page of the file.
    pub fn add(&mut self, source: u32, result: PageResult) {
        if let Some(slot @ None) = self.results.get_mut(source as usize) {
            *slot = Some(result);
            if let Some(page) = self.map.shown(source) {
                self.count(page);
            }
        }
    }

    /// Adds the result for a page of the window to what is known about all of them.
    fn count(&mut self, page: u32) {
        let result = self.map.in_file(page).map(|page| page as usize);
        if let Some(result) = result.and_then(|page| self.results[page].as_ref()) {
            self.searched += 1;
            self.counts.add(page as usize, result.matches.len());
            self.has_text |= result.has_text;
            self.is_garbled |= result.is_garbled;
        }
    }

    /// Goes along with the pages to where an edit has moved them.
    ///
    /// Matches on deleted pages are left out until these come back. If the current one is among
    /// them, the next one after it takes its place.
    pub fn rearrange(&mut self, map: Arc<PageMap>, moves: &Moves) {
        self.map = map;
        self.searched = 0;
        self.counts = Counts::new(self.map.len());
        (self.has_text, self.is_garbled) = (false, false);
        for page in 0..self.map.len() as u32 {
            self.count(page);
        }
        self.anchor = self.anchor.rearranged(moves);
        if let Some(hit) = self.current {
            self.current = moves.to(hit.page).map(|page| Hit { page, ..hit });
            if self.current.is_none() {
                self.anchor = Anchor::at_start(moves.nearest(hit.page));
                self.steps = 0;
                // The user has not asked to go there.
                self.settle();
            }
        }
    }

    /// Ends the search, because the document's text cannot be read.
    pub fn fail(&mut self) {
        self.unreadable = true;
    }

    /// Asks to move by `steps` matches; [`settle`](Self::settle) carries it out.
    pub fn step(&mut self, steps: i64) {
        self.stepped = true;
        self.steps = self.steps.saturating_add(steps);
    }

    /// Moves to the wanted match as far as the results allow.
    ///
    /// Returns `true` if there is a new current match.
    pub fn settle(&mut self) -> bool {
        let before = self.current;
        loop {
            let seek = match self.current {
                None => self.first(),
                Some(hit) if self.steps > 0 => self.after(hit.page, hit.index + 1),
                Some(hit) if self.steps < 0 => self.before(hit),
                Some(_) => break,
            };
            match seek {
                Seek::Found(hit) => {
                    if self.current.is_some() {
                        self.steps -= self.steps.signum();
                    }
                    self.current = Some(hit);
                }
                Seek::Unknown => break,
                Seek::Nothing => {
                    self.steps = 0;
                    break;
                }
            }
        }
        self.current != before
    }

    /// Returns where to start when the user goes on typing.
    ///
    /// That is where this search started, so that every letter narrows down the
    /// same matches; or the current match, once the user has chosen one.
    pub fn next_anchor(&self) -> Anchor {
        match (self.current, self.current_rects()) {
            (Some(hit), [first, ..]) if self.stepped => Anchor {
                page: hit.page,
                y: first.y0,
                turn: Turn::default(),
            },
            _ => self.anchor,
        }
    }

    /// Makes a match the current one; one that does not exist changes nothing.
    pub fn select(&mut self, hit: Hit) {
        if self.matches(hit.page).is_some_and(|m| hit.index < m.len()) {
            self.current = Some(hit);
            self.steps = 0;
            self.stepped = true;
        }
    }

    /// Returns the number of matches so far.
    pub fn total(&self) -> usize {
        self.counts.total()
    }

    /// Returns how many matches there are before `hit`, as far as is known.
    pub fn row_of(&self, hit: Hit) -> usize {
        self.counts.before(hit.page as usize) + hit.index
    }

    /// Returns the match with this many before it.
    pub fn hit_at(&self, row: usize) -> Option<Hit> {
        let (page, index) = self.counts.find(row)?;
        Some(Hit {
            page: page as u32,
            index,
        })
    }

    /// Returns the current match.
    pub fn current(&self) -> Option<Hit> {
        self.current
    }

    /// Returns the areas of the current match on its page, in points.
    pub fn current_rects(&self) -> &[Rect] {
        self.current.map_or(&[], |hit| {
            self.matches(hit.page)
                .map_or(&[], |m| m.match_rects(hit.index))
        })
    }

    /// Returns the matches on a page, or `None` if it has not been searched yet.
    pub fn matches(&self, page: u32) -> Option<&PageMatches> {
        let source = self.map.in_file(page)?;
        let result = self.results.get(source as usize)?.as_ref()?;
        Some(&result.matches)
    }

    /// Returns whether every page has been searched.
    pub fn is_finished(&self) -> bool {
        self.searched == self.map.len()
    }

    /// Describes the result so far for the user.
    pub fn status(&self) -> String {
        let more = if self.is_finished() { "" } else { " …" };
        match self.current {
            Some(hit) => {
                format!("{} of {}{more}", self.row_of(hit) + 1, self.total())
            }
            None if self.unreadable => "The text of this document cannot be read".into(),
            None if !self.is_finished() => "Searching …".into(),
            None if self.is_garbled => "No matches, but some text cannot be read".into(),
            None if self.has_text => "No matches".into(),
            None => "This document has no searchable text".into(),
        }
    }

    /// Describes for the user how many matches there are; without any, why.
    pub fn summary(&self) -> String {
        let total = self.total();
        if total == 0 {
            return self.status();
        }
        let matches = counted(total, "match", "matches");
        if self.is_finished() {
            format!(
                "{matches} on {}",
                counted(self.counts.pages(), "page", "pages")
            )
        } else {
            format!("{matches} so far …")
        }
    }

    fn first(&self) -> Seek {
        let Some(matches) = self.matches(self.anchor.page) else {
            return if self.is_finished() {
                Seek::Nothing
            } else {
                Seek::Unknown
            };
        };
        let Anchor { y, turn, .. } = self.anchor;
        let is_below = |r: &Rect| turn.area_shown(r).y1 > y;
        let below = (0..matches.len())
            .find(|&i| matches.match_rects(i).iter().any(is_below))
            .unwrap_or(matches.len());
        self.after(self.anchor.page, below)
    }

    /// Looks for the first match from `index` on, wrapping around at the end.
    fn after(&self, page: u32, index: usize) -> Seek {
        if self.matches(page).is_some_and(|m| index < m.len()) {
            return Seek::Found(Hit { page, index });
        }
        let others = (page + 1..self.map.len() as u32).chain(0..=page);
        self.search(others, |_| 0)
    }

    /// Looks for the last match before `hit`, wrapping around at the start.
    fn before(&self, hit: Hit) -> Seek {
        if let Some(index) = hit.index.checked_sub(1) {
            return Seek::Found(Hit { index, ..hit });
        }
        let pages = hit.page..self.map.len() as u32;
        let others = (0..hit.page).rev().chain(pages.rev());
        self.search(others, |count| count - 1)
    }

    fn search(&self, pages: impl Iterator<Item = u32>, pick: impl Fn(usize) -> usize) -> Seek {
        for page in pages {
            match self.matches(page) {
                None => return Seek::Unknown,
                Some(m) if m.len() > 0 => {
                    let index = pick(m.len());
                    return Seek::Found(Hit { page, index });
                }
                Some(_) => {}
            }
        }
        Seek::Nothing
    }
}

/// Returns a number with commas between thousands and the word for what it counts.
fn counted(number: usize, one: &str, many: &str) -> String {
    let digits = number.to_string();
    let mut out = String::new();
    for (i, digit) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(digit);
    }
    out + " " + if number == 1 { one } else { many }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::page_map::tests::{after, back, delete, move_to, unchanged};

    /// A place on a page that nobody has turned.
    fn anchor(page: u32, y: f32) -> Anchor {
        Anchor {
            page,
            y,
            turn: Turn::default(),
        }
    }

    fn line(y: f32) -> Vec<Rect> {
        vec![Rect {
            x0: 0.0,
            y0: y,
            x1: 10.0,
            y1: y + 10.0,
        }]
    }

    /// A page with matches at these heights.
    fn page(ys: &[f32]) -> PageResult {
        PageResult {
            matches: ys.iter().map(|&y| line(y)).collect(),
            has_text: true,
            is_garbled: false,
        }
    }

    fn at(page: u32, index: usize) -> Option<Hit> {
        Some(Hit { page, index })
    }

    fn search(pages: u32, page: u32, y: f32) -> Search {
        Search::new(1, Arc::new(unchanged(pages)), anchor(page, y))
    }

    #[test]
    fn matches_over_several_lines_stay_together() {
        let two_lines = [line(0.0), line(20.0)].concat();
        let nowhere = Vec::new();
        let m: PageMatches = [line(5.0), two_lines, nowhere, line(40.0)]
            .into_iter()
            .collect();
        assert_eq!(m.len(), 3);
        assert_eq!(m.match_rects(0)[0].y0, 5.0);
        assert_eq!(m.match_rects(1).len(), 2);
        assert_eq!(m.match_rects(2)[0].y0, 40.0);
        assert_eq!(m.rects().len(), 4);
    }

    #[test]
    fn starts_at_the_first_match_below_the_anchor() {
        let mut s = search(3, 1, 50.0);
        s.add(1, page(&[10.0, 45.0, 90.0]));
        assert!(s.settle());
        assert_eq!(s.current(), at(1, 1));
        assert_eq!(s.current_rects()[0].y0, 45.0);
    }

    #[test]
    fn waits_for_pages_on_the_way() {
        let mut s = search(4, 1, 0.0);
        s.add(3, page(&[1.0]));
        assert!(!s.settle());
        s.add(1, page(&[]));
        assert!(!s.settle(), "page 2 may still have an earlier match");
        s.add(2, page(&[]));
        assert!(s.settle());
        assert_eq!(s.current(), at(3, 0));
    }

    #[test]
    fn wraps_around_to_matches_above_the_anchor() {
        let mut s = search(2, 1, 100.0);
        s.add(1, page(&[10.0]));
        assert!(!s.settle(), "page 0 comes first");
        s.add(0, page(&[]));
        assert!(s.settle());
        assert_eq!(s.current(), at(1, 0));
    }

    #[test]
    fn stepping_goes_through_all_matches_in_a_circle() {
        let mut s = search(3, 0, 0.0);
        s.add(0, page(&[1.0, 2.0]));
        s.add(1, page(&[]));
        s.add(2, page(&[3.0]));
        s.settle();
        let mut seen = Vec::new();
        for _ in 0..4 {
            seen.push(s.current().unwrap());
            s.step(1);
            assert!(s.settle());
        }
        assert_eq!(seen.last(), seen.first());
        assert_eq!(s.current(), at(0, 1));
        s.step(-2);
        s.settle();
        assert_eq!(s.current(), at(2, 0));
    }

    #[test]
    fn steps_wait_for_results() {
        let mut s = search(3, 0, 0.0);
        s.add(0, page(&[1.0]));
        s.settle();
        s.step(-1);
        assert!(!s.settle());
        s.add(1, page(&[5.0]));
        assert!(!s.settle(), "the last page is not known yet");
        s.add(2, page(&[]));
        assert!(s.settle());
        assert_eq!(s.current(), at(1, 0));
    }

    #[test]
    fn typing_on_starts_where_the_search_did() {
        let mut s = search(2, 0, 7.0);
        s.add(0, page(&[20.0, 40.0]));
        s.settle();
        let here = anchor;
        assert_eq!(s.next_anchor(), here(0, 7.0));
        s.step(1);
        s.settle();
        assert_eq!(s.next_anchor(), here(0, 40.0));
    }

    #[test]
    fn a_single_match_stays_current() {
        let mut s = search(1, 0, 0.0);
        s.add(0, page(&[1.0]));
        s.settle();
        for step in [1, -1] {
            s.step(step);
            assert!(!s.settle());
            assert_eq!(s.current(), at(0, 0));
        }
    }

    #[test]
    fn status_counts_in_document_order() {
        let mut s = search(3, 1, 0.0);
        assert_eq!(s.status(), "Searching …");
        s.add(1, page(&[1.0, 2.0]));
        s.settle();
        assert_eq!(s.status(), "1 of 2 …");
        s.add(0, page(&[1.0, 2.0]));
        s.add(2, page(&[]));
        s.settle();
        assert_eq!(s.status(), "3 of 4");
    }

    #[test]
    fn status_tells_missing_matches_from_missing_text() {
        let mut s = search(1, 0, 0.0);
        s.step(1);
        s.add(0, page(&[]));
        assert!(!s.settle());
        assert_eq!(s.status(), "No matches");
        s = search(1, 0, 0.0);
        s.fail();
        assert_eq!(s.status(), "The text of this document cannot be read");
        let mut s = search(1, 0, 0.0);
        s.add(0, PageResult::default());
        assert_eq!(s.status(), "This document has no searchable text");
        let mut s = search(2, 0, 0.0);
        s.add(0, page(&[]));
        let garbled = PageResult {
            is_garbled: true,
            ..page(&[])
        };
        s.add(1, garbled);
        assert_eq!(s.status(), "No matches, but some text cannot be read");
    }

    #[test]
    fn a_chosen_match_becomes_the_current_one() {
        let mut s = search(3, 1, 0.0);
        s.add(0, page(&[1.0, 2.0]));
        s.step(1);
        // Even before the search knows where to begin.
        s.select(Hit { page: 0, index: 1 });
        assert!(!s.settle());
        assert_eq!(s.current(), at(0, 1));
        assert_eq!(s.next_anchor(), anchor(0, 2.0));
        for (page, index) in [(0, 2), (1, 0), (9, 0)] {
            s.select(Hit { page, index });
            assert_eq!(s.current(), at(0, 1));
        }
        s.add(1, page(&[3.0]));
        s.step(1);
        s.settle();
        assert_eq!(s.current(), at(1, 0));
    }

    #[test]
    fn rows_and_matches_belong_together() {
        let mut s = search(4, 2, 0.0);
        s.add(2, page(&[1.0, 2.0]));
        assert_eq!((s.hit_at(1), s.hit_at(2)), (at(2, 1), None));
        s.add(0, page(&[1.0]));
        assert_eq!(s.row_of(Hit { page: 2, index: 1 }), 2);
        assert_eq!(s.hit_at(0), at(0, 0));
    }

    #[test]
    fn the_summary_counts_matches_and_pages() {
        let mut s = search(3, 0, 0.0);
        assert_eq!(s.summary(), "Searching …");
        s.add(0, page(&[1.0]));
        assert_eq!(s.summary(), "1 match so far …");
        s.add(1, page(&[]));
        s.add(2, page(&vec![1.0; 1_234_566]));
        assert_eq!(s.summary(), "1,234,567 matches on 2 pages");
        assert_eq!(counted(100, "", ""), "100 ");
        for (ys, summary) in [(&[][..], "No matches"), (&[1.0], "1 match on 1 page")] {
            let mut s = search(1, 0, 0.0);
            s.add(0, page(ys));
            assert_eq!(s.summary(), summary);
        }
    }

    /// A search in five pages, with as many matches on each as its number.
    fn found() -> Search {
        let mut s = search(5, 0, 0.0);
        for number in 0..5u16 {
            let ys: Vec<f32> = (0..number).map(f32::from).collect();
            s.add(number.into(), page(&ys));
        }
        assert!(s.settle());
        s
    }

    #[test]
    fn matches_go_along_with_their_pages() {
        let mut s = found();
        s.select(Hit { page: 3, index: 1 });
        assert_eq!(s.status(), "5 of 10");
        let (map, moves) = after(5, vec![move_to(&[3], 0)]);
        s.rearrange(Arc::new(map), &moves);
        assert_eq!((s.current(), s.status().as_str()), (at(0, 1), "2 of 10"));
        let counts: Vec<usize> = (0..5).map(|page| s.matches(page).unwrap().len()).collect();
        assert_eq!(counts, [3, 0, 1, 2, 4]);
        // The order in which they follow each other is another one, too.
        s.step(2);
        assert!(s.settle());
        assert_eq!(s.current(), at(2, 0));
        s.step(-1);
        s.settle();
        assert_eq!(s.current(), at(0, 2));
        assert_eq!(s.hit_at(4), at(3, 0));
    }

    #[test]
    fn matches_on_deleted_pages_wait_for_them_to_come_back() {
        let mut s = found();
        s.select(Hit { page: 3, index: 1 });
        let (map, moves) = after(5, vec![delete(&[2, 3])]);
        s.rearrange(Arc::new(map), &moves);
        // The next one after it is the current one now, and nobody has to go there.
        assert_eq!((s.current(), s.status().as_str()), (at(2, 0), "2 of 5"));
        assert!(!s.settle());
        assert_eq!(s.summary(), "5 matches on 2 pages");
        s.rearrange(Arc::new(unchanged(5)), &back(&moves));
        assert_eq!((s.current(), s.status().as_str()), (at(4, 0), "7 of 10"));
    }

    #[test]
    fn a_search_goes_on_while_pages_are_deleted() {
        let mut s = search(4, 1, 5.0);
        s.add(1, page(&[]));
        s.add(3, page(&[1.0]));
        let (map, moves) = after(4, vec![delete(&[1, 2])]);
        s.rearrange(Arc::new(map), &moves);
        // It began on a page that is gone. Nobody has to wait for the other one.
        assert!(s.settle() && !s.is_finished());
        assert_eq!(s.current(), at(1, 0));
        s.add(2, page(&[1.0, 2.0]));
        assert_eq!((s.total(), s.is_finished()), (1, false));
        s.add(0, page(&[]));
        assert!(s.is_finished());
        s.rearrange(Arc::new(unchanged(4)), &back(&moves));
        assert!(s.is_finished());
        assert_eq!((s.total(), s.current()), (3, at(3, 0)));
    }

    #[test]
    fn pages_that_are_left_decide_whether_there_is_text() {
        let mut s = search(2, 0, 0.0);
        s.add(0, page(&[]));
        s.add(1, PageResult::default());
        assert_eq!(s.status(), "No matches");
        let (map, moves) = after(2, vec![delete(&[0])]);
        s.rearrange(Arc::new(map), &moves);
        assert_eq!(s.status(), "This document has no searchable text");
    }

    #[test]
    fn results_count_once_and_only_for_existing_pages() {
        let mut s = search(1, 0, 0.0);
        s.add(0, page(&[1.0]));
        s.add(0, page(&[1.0]));
        s.add(7, page(&[1.0]));
        s.settle();
        assert_eq!(s.status(), "1 of 1");
    }
}
