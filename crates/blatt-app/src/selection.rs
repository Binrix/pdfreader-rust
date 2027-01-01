//! What is selected in the document, and how mouse and keyboard change it.
//!
//! The mouse can be faster than the thread that reads the text. Press and
//! pointer are therefore kept as places on the paper, and become places in the
//! text as soon as the text of their pages is there.

use std::collections::BTreeMap;
use std::ops::Range;
use std::time::{Duration, Instant};

use blatt_text::{Point, Rect, SelectableText};
use blatt_view::PagePoint;

use crate::page_map::Moves;
use crate::page_texts::PageCache;

/// Longest time between two clicks that belong together, the default of Windows.
const CLICK_PAUSE: Duration = Duration::from_millis(500);
/// Farthest the mouse may move between them, in logical pixels.
pub const CLICK_DISTANCE: f32 = 4.0;

/// A place between two characters of the document.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct Place {
    pub page: u32,
    /// Number of characters on the page before it; more than there are stands for the end.
    pub at: usize,
}

/// A passage of the document.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Span {
    pub start: Place,
    pub end: Place,
}

/// What a selection grows by.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Unit {
    Character,
    Word,
    Line,
}

/// Where the user began to select and where they have got to, in either order.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Selection {
    anchor: Span,
    head: Span,
}

/// Selecting with the mouse, from the press of the button until the text is known.
#[derive(Debug, Clone, Copy)]
struct Drag {
    unit: Unit,
    /// Where it began; `None` once the selection has its anchor.
    start: Option<PagePoint>,
    pointer: PagePoint,
    is_held: bool,
}

#[derive(Debug, Clone, Copy)]
struct Press {
    at: (f32, f32),
    time: Instant,
    clicks: u32,
}

/// The selection in a document and the state of the mouse that makes it.
#[derive(Debug, Default)]
pub struct Selector {
    selection: Option<Selection>,
    drag: Option<Drag>,
    last_press: Option<Press>,
}

impl Span {
    /// Returns the smallest passage that contains both.
    fn union(self, other: Self) -> Self {
        Self {
            start: self.start.min(other.start),
            end: self.end.max(other.end),
        }
    }

    /// Returns which characters of a page are part of this, or `None` if the page is not.
    pub fn on_page(&self, page: u32) -> Option<Range<usize>> {
        let (start, end) = (self.start, self.end);
        if !(start.page..=end.page).contains(&page) {
            return None;
        }
        let from = if page == start.page { start.at } else { 0 };
        let to = if page == end.page { end.at } else { usize::MAX };
        (from < to).then_some(from..to)
    }
}

impl Selection {
    /// Returns the selection after an edit has moved the pages, or `None` if what is selected does
    /// not follow each other any more.
    ///
    /// It shrinks when pages are deleted, and grows by those that come back in between.
    fn rearranged(self, moves: &Moves) -> Option<Self> {
        let all = self.anchor.union(self.head);
        let pages: Vec<u32> = (all.start.page..=all.end.page)
            .filter_map(|page| moves.to(page))
            .collect();
        let (first, last) = (*pages.first()?, *pages.last()?);
        let between = (first..=last).filter(|&page| moves.origin(page).is_some());
        if !between.eq(pages.iter().copied()) {
            return None;
        }
        let place = |place: Place| match moves.to(place.page) {
            Some(page) => Place { page, ..place },
            None if place.page == all.start.page => Place { page: first, at: 0 },
            None => Place {
                page: last,
                at: usize::MAX,
            },
        };
        let span = |span: Span| Span {
            start: place(span.start),
            end: place(span.end),
        };
        Some(Self {
            anchor: span(self.anchor),
            head: span(self.head),
        })
    }
}

impl Selector {
    /// Goes along with the pages to where an edit has moved them, as far as the selection can.
    pub fn rearrange(&mut self, moves: &Moves) {
        self.drag = None;
        self.last_press = None;
        self.selection = self.selection.and_then(|s| s.rearranged(moves));
    }

    /// Takes in a press of the mouse button at `point`.
    ///
    /// `at` is the same place in logical pixels of the window. A second press
    /// there selects words, a third one lines. With `extend`, what is selected
    /// stays and grows or shrinks to `point`.
    pub fn press(&mut self, at: (f32, f32), now: Instant, point: PagePoint, extend: bool) {
        let again = self.last_press.filter(|_| self.is_repeated(at, now));
        let clicks = again.map_or(1, |p| p.clicks + 1);
        self.last_press = Some(Press {
            at,
            time: now,
            clicks,
        });
        let is_known = extend && self.selection.is_some();
        // The press before may still wait for the text; its start counts, not this one.
        let waiting = self.drag.filter(|_| extend).and_then(|drag| drag.start);
        if !is_known {
            self.selection = None;
        }
        self.drag = Some(Drag {
            unit: match clicks {
                1 => Unit::Character,
                2 => Unit::Word,
                _ => Unit::Line,
            },
            start: (!is_known).then_some(waiting.unwrap_or(point)),
            pointer: point,
            is_held: true,
        });
    }

    /// Returns whether a press now at `at` makes the last click a double or triple one.
    pub fn is_repeated(&self, at: (f32, f32), now: Instant) -> bool {
        self.last_press.is_some_and(|p| {
            now.duration_since(p.time) <= CLICK_PAUSE
                && (p.at.0 - at.0).hypot(p.at.1 - at.1) <= CLICK_DISTANCE
        })
    }

    /// Notes where the mouse is while its button is held.
    pub fn move_to(&mut self, point: PagePoint) {
        if let Some(drag) = self.drag.as_mut().filter(|drag| drag.is_held) {
            drag.pointer = point;
        }
    }

    /// Notes that the mouse button is no longer held.
    pub fn release(&mut self) {
        if let Some(drag) = &mut self.drag {
            drag.is_held = false;
        }
    }

    /// Returns whether the mouse button is held.
    pub fn is_held(&self) -> bool {
        self.drag.is_some_and(|drag| drag.is_held)
    }

    /// Returns whether it is known what the mouse has selected.
    pub fn is_settled(&self) -> bool {
        self.drag.is_none()
    }

    /// Returns how many clicks have followed each other at last; the third one selects a line.
    pub fn clicks(&self) -> u32 {
        self.last_press.map_or(0, |press| press.clicks)
    }

    /// Returns the pages whose text decides what is selected.
    pub fn awaited(&self) -> impl Iterator<Item = u32> + use<> {
        let drag = self.drag;
        let start = drag.and_then(|drag| drag.start);
        start
            .into_iter()
            .chain(drag.map(|d| d.pointer))
            .map(|p| p.page)
    }

    /// Brings the selection up to where the mouse is, as far as the text is known.
    pub fn follow(&mut self, texts: &PageCache) {
        let Some(mut drag) = self.drag else { return };
        if let Some(start) = drag.start {
            let Some(anchor) = span_at(texts, start, drag.unit) else {
                return;
            };
            self.selection = Some(Selection {
                anchor,
                head: anchor,
            });
            drag.start = None;
            self.drag = Some(drag);
        }
        let head = span_at(texts, drag.pointer, drag.unit);
        if let (Some(selection), Some(head)) = (&mut self.selection, head) {
            selection.head = head;
            if !drag.is_held {
                self.drag = None;
            }
        }
    }

    /// Selects the text of `pages` pages, which is the whole document.
    pub fn select_all(&mut self, pages: usize) {
        self.clear();
        let Some(last) = pages.checked_sub(1) else {
            return;
        };
        let place = |page, at| Place { page, at };
        let edge = |place| Span {
            start: place,
            end: place,
        };
        self.selection = Some(Selection {
            anchor: edge(place(0, 0)),
            head: edge(place(last as u32, usize::MAX)),
        });
    }

    /// Selects nothing.
    pub fn clear(&mut self) {
        self.selection = None;
        self.drag = None;
    }

    /// Returns what is selected, or `None` if that is not a single character.
    pub fn span(&self) -> Option<Span> {
        let selection = self.selection?;
        let span = selection.anchor.union(selection.head);
        (span.start < span.end).then_some(span)
    }
}

/// Returns what of the text belongs to `point`, or `None` as long as it has not been read.
fn span_at(texts: &PageCache, point: PagePoint, unit: Unit) -> Option<Span> {
    let text = texts.get(point.page)?;
    let p = Point {
        x: point.x as f32,
        y: point.y as f32,
    };
    let chars = match unit {
        Unit::Character => text.caret_at(p).map(|at| at..at),
        Unit::Word => text.word_at(p),
        Unit::Line => text.line_at(p),
    };
    // A page without text is passed over like a single place.
    let chars = chars.unwrap_or(0..0);
    let place = |at| Place {
        page: point.page,
        at,
    };
    Some(Span {
        start: place(chars.start),
        end: place(chars.end),
    })
}

/// The areas to highlight on the pages in view.
#[derive(Debug, Default)]
pub struct MarkedPages {
    pages: BTreeMap<u32, MarkedPage>,
    versions: u64,
}

#[derive(Debug)]
struct MarkedPage {
    chars: Range<usize>,
    areas: Vec<Rect>,
    version: u64,
}

impl MarkedPages {
    /// Forgets all areas, because the pages have been moved.
    pub fn clear(&mut self) {
        self.pages.clear();
    }

    /// Brings the areas in line with the selection, for the pages `visible` only.
    ///
    /// Pages whose text has not been read yet have no areas.
    pub fn update(&mut self, span: Option<Span>, visible: Range<u32>, texts: &PageCache) {
        self.pages.retain(|page, _| visible.contains(page));
        for page in visible {
            let chars = span.and_then(|span| span.on_page(page));
            let (Some(chars), Some(text)) = (chars, texts.get(page)) else {
                self.pages.remove(&page);
                continue;
            };
            if self.pages.get(&page).is_none_or(|p| p.chars != chars) {
                self.mark(page, chars, text);
            }
        }
    }

    fn mark(&mut self, page: u32, chars: Range<usize>, text: &SelectableText) {
        self.versions += 1;
        let marked = MarkedPage {
            areas: text.areas(chars.clone()),
            chars,
            version: self.versions,
        };
        self.pages.insert(page, marked);
    }

    /// Returns the areas on a page, in points.
    pub fn areas(&self, page: u32) -> &[Rect] {
        self.pages.get(&page).map_or(&[], |p| &p.areas)
    }

    /// Returns a number that is another one whenever the areas of the page are others.
    pub fn version(&self, page: u32) -> u64 {
        self.pages.get(&page).map_or(0, |p| p.version)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::page_map::tests::{after, back, delete, move_to};
    use crate::page_texts::tests::cache;

    /// Lines 20 points apart, the first one with its middle at y = 97; letters of `HELVETICA`
    /// at 12 points. Text starts at x = 20.
    const PAGES: [&str; 3] = ["one two\nthree four", "", "five six"];

    fn on(page: u32, x: f64, y: f64) -> PagePoint {
        PagePoint { page, x, y }
    }

    /// A mouse with a clock of its own.
    struct Mouse {
        selector: Selector,
        texts: PageCache,
        now: Instant,
    }

    impl Mouse {
        fn new() -> Self {
            Self {
                selector: Selector::default(),
                texts: cache(&PAGES),
                now: Instant::now(),
            }
        }

        fn press(&mut self, point: PagePoint, extend: bool) {
            self.now += Duration::from_millis(100);
            let at = (point.x as f32, point.y as f32 + 1000.0 * point.page as f32);
            self.selector.press(at, self.now, point, extend);
            self.selector.follow(&self.texts);
        }

        fn drag(&mut self, point: PagePoint) {
            self.selector.move_to(point);
            self.selector.follow(&self.texts);
        }

        fn click(&mut self, point: PagePoint) {
            self.press(point, false);
            self.release();
        }

        fn release(&mut self) {
            self.selector.release();
            self.selector.follow(&self.texts);
        }

        fn pause(&mut self) {
            self.now += Duration::from_secs(1);
        }

        /// The selected text, with a bar between pages.
        fn selected(&self) -> String {
            let Some(span) = self.selector.span() else {
                return String::new();
            };
            let pages = (span.start.page..=span.end.page).map(|page| {
                let text = self.texts.get(page).unwrap();
                span.on_page(page)
                    .map_or(String::new(), |chars| text.excerpt(chars).text)
            });
            pages.collect::<Vec<_>>().join("|")
        }
    }

    const FIRST: f64 = 97.0;
    const SECOND: f64 = 117.0;
    const LEFT: f64 = 1.0;
    const RIGHT: f64 = 190.0;

    #[test]
    fn dragging_selects_between_press_and_pointer_in_both_directions() {
        for backwards in [false, true] {
            let mut m = Mouse::new();
            let (mut from, mut to) = (on(0, 43.0, FIRST), on(0, 47.0, SECOND));
            if backwards {
                std::mem::swap(&mut from, &mut to);
            }
            m.press(from, false);
            assert_eq!(m.selected(), "");
            m.drag(to);
            assert_eq!(m.selected(), "two\nthree", "{backwards}");
            m.release();
            assert!(!m.selector.is_held());
            m.drag(on(0, LEFT, FIRST));
            assert_eq!(m.selected(), "two\nthree", "the button is up");
        }
    }

    #[test]
    fn the_selection_shrinks_when_the_pointer_comes_back() {
        let mut m = Mouse::new();
        m.press(on(0, LEFT, SECOND), false);
        m.drag(on(0, RIGHT, SECOND));
        assert_eq!(m.selected(), "three four");
        m.drag(on(0, 47.0, SECOND));
        assert_eq!(m.selected(), "three");
        m.drag(on(0, LEFT, FIRST));
        assert_eq!(m.selected(), "one two");
        m.drag(on(0, LEFT, SECOND));
        assert_eq!(m.selected(), "");
    }

    #[test]
    fn a_selection_reaches_over_pages_with_and_without_text() {
        let mut m = Mouse::new();
        m.press(on(0, LEFT, SECOND), false);
        m.drag(on(1, 50.0, 50.0));
        assert_eq!(m.selected(), "three four|");
        m.drag(on(2, 40.0, FIRST));
        assert_eq!(m.selected(), "three four||five");
        // Beginning on the empty page selects from there on.
        m.press(on(1, 50.0, 50.0), false);
        m.drag(on(2, 40.0, FIRST));
        assert_eq!(m.selected(), "|five");
    }

    #[test]
    fn two_clicks_select_a_word_and_three_a_line() {
        let mut m = Mouse::new();
        m.click(on(0, 50.0, FIRST));
        assert_eq!(m.selected(), "");
        m.click(on(0, 50.0, FIRST));
        assert_eq!(m.selected(), "two");
        m.click(on(0, 51.0, FIRST));
        assert_eq!(m.selected(), "one two");
        m.click(on(0, 51.0, FIRST));
        assert_eq!(m.selected(), "one two");
        m.pause();
        m.click(on(0, 51.0, FIRST));
        assert_eq!(m.selected(), "", "a click later starts anew");
        m.click(on(0, 30.0, FIRST));
        assert_eq!(m.selected(), "", "and so does one elsewhere");
    }

    #[test]
    fn dragging_on_from_a_double_click_keeps_whole_words() {
        let mut m = Mouse::new();
        m.click(on(0, 50.0, FIRST));
        m.press(on(0, 50.0, FIRST), false);
        m.drag(on(0, 35.0, SECOND));
        assert_eq!(m.selected(), "two\nthree");
        m.drag(on(0, 25.0, FIRST));
        assert_eq!(m.selected(), "one two");
        m.release();
        m.pause();
        for _ in 0..2 {
            m.click(on(0, 25.0, SECOND));
        }
        m.press(on(0, 25.0, SECOND), false);
        m.drag(on(0, 25.0, FIRST));
        assert_eq!(m.selected(), "one two\nthree four", "whole lines");
    }

    #[test]
    fn shift_moves_the_end_that_was_dragged_last() {
        let mut m = Mouse::new();
        m.click(on(0, LEFT, SECOND));
        m.press(on(0, 47.0, SECOND), true);
        assert_eq!(m.selected(), "three");
        m.release();
        m.press(on(0, LEFT, FIRST), true);
        assert_eq!(m.selected(), "one two");
        m.drag(on(0, RIGHT, SECOND));
        assert_eq!(m.selected(), "three four");
        m.release();
        // A word that has been double-clicked stays part of it on either side.
        m.pause();
        m.click(on(0, 50.0, FIRST));
        m.click(on(0, 50.0, FIRST));
        m.press(on(0, LEFT, FIRST), true);
        assert_eq!(m.selected(), "one two");
        m.press(on(0, RIGHT, SECOND), true);
        assert_eq!(m.selected(), "two\nthree four");
    }

    #[test]
    fn shift_without_a_selection_begins_one() {
        let mut m = Mouse::new();
        m.press(on(0, LEFT, FIRST), true);
        assert_eq!(m.selected(), "");
        m.drag(on(0, RIGHT, FIRST));
        assert_eq!(m.selected(), "one two");
        m.selector.clear();
        assert_eq!(m.selected(), "");
        m.drag(on(0, RIGHT, SECOND));
        assert_eq!(m.selected(), "", "the drag has ended as well");
    }

    #[test]
    fn everything_can_be_selected_without_any_text() {
        let mut m = Mouse::new();
        m.selector.select_all(3);
        let span = m.selector.span().unwrap();
        assert_eq!(m.selected(), "one two\nthree four||five six");
        assert_eq!(span.on_page(3), None);
        assert!(m.selector.awaited().next().is_none());
        m.selector.select_all(0);
        assert_eq!(m.selector.span(), None);
    }

    #[test]
    fn a_drag_before_the_text_is_there_is_made_up_for() {
        let mut m = Mouse::new();
        let texts = std::mem::replace(&mut m.texts, cache(&[]));
        m.press(on(0, 43.0, FIRST), false);
        m.drag(on(2, 40.0, FIRST));
        m.release();
        assert_eq!(m.selector.span(), None);
        assert_eq!(m.selector.awaited().collect::<Vec<_>>(), [0, 2]);
        // Only the page of the press has arrived: nothing to show yet.
        m.texts = cache(&PAGES[..1]);
        m.selector.follow(&m.texts);
        assert_eq!(m.selector.span(), None);
        assert_eq!(m.selector.awaited().collect::<Vec<_>>(), [2]);
        m.texts = texts;
        m.selector.follow(&m.texts);
        assert_eq!(m.selected(), "two\nthree four||five");
        assert!(m.selector.awaited().next().is_none());
    }

    #[test]
    fn an_extending_click_before_the_text_is_there_keeps_the_start() {
        let mut m = Mouse::new();
        let texts = std::mem::replace(&mut m.texts, cache(&[]));
        m.click(on(0, LEFT, FIRST));
        m.press(on(0, RIGHT, SECOND), true);
        m.release();
        m.texts = texts;
        m.selector.follow(&m.texts);
        assert_eq!(m.selected(), "one two\nthree four");
    }

    #[test]
    fn only_visible_pages_are_marked_and_only_when_something_changes() {
        let texts = cache(&PAGES);
        let mut selector = Selector::default();
        selector.select_all(3);
        let mut marked = MarkedPages::default();
        marked.update(selector.span(), 0..2, &texts);
        assert_eq!(marked.areas(0).len(), 2);
        assert!(marked.areas(1).is_empty() && marked.areas(2).is_empty());
        let version = marked.version(0);
        marked.update(selector.span(), 0..3, &texts);
        assert_eq!(marked.version(0), version);
        assert_eq!(marked.areas(2).len(), 1);
        assert_ne!(marked.version(2), version);
        let part = Span {
            start: Place { page: 0, at: 3 },
            end: Place { page: 0, at: 7 },
        };
        marked.update(Some(part), 0..3, &texts);
        assert_eq!(marked.areas(0).len(), 1);
        assert_ne!(marked.version(0), version);
        assert!(marked.areas(2).is_empty());
        marked.update(None, 0..3, &texts);
        assert!(marked.areas(0).is_empty());
    }

    #[test]
    fn pages_without_text_yet_are_marked_later() {
        let mut selector = Selector::default();
        selector.select_all(3);
        let mut marked = MarkedPages::default();
        marked.update(selector.span(), 0..3, &cache(&[]));
        assert!(marked.areas(0).is_empty());
        marked.update(selector.span(), 0..3, &cache(&PAGES));
        assert_eq!(marked.areas(0).len(), 2);
    }

    /// A selection from one place to another, given as page and number of characters.
    fn selected(start: (u32, usize), end: (u32, usize)) -> Selector {
        let edge = |(page, at)| {
            let place = Place { page, at };
            Span {
                start: place,
                end: place,
            }
        };
        Selector {
            selection: Some(Selection {
                anchor: edge(start),
                head: edge(end),
            }),
            ..Selector::default()
        }
    }

    fn ends(selector: &Selector) -> Option<((u32, usize), (u32, usize))> {
        let span = selector.span()?;
        let place = |place: Place| (place.page, place.at);
        Some((place(span.start), place(span.end)))
    }

    #[test]
    fn a_selection_goes_along_with_its_pages() {
        let changed = |start, end, commands| {
            let mut s = selected(start, end);
            s.rearrange(&after(9, commands).1);
            ends(&s)
        };
        let end = usize::MAX;
        // Pages before it go.
        let moved = changed((4, 3), (5, 7), vec![delete(&[0, 2])]);
        assert_eq!(moved, Some(((2, 3), (3, 7))));
        // Selected from the end to the start, with one of its pages.
        let moved = changed((6, 7), (4, 3), vec![delete(&[5])]);
        assert_eq!(moved, Some(((4, 3), (5, 7))));
        // The page goes where it ends, or where it begins, or all of them.
        let moved = changed((4, 3), (6, 7), vec![delete(&[6])]);
        assert_eq!(moved, Some(((4, 3), (5, end))));
        let moved = changed((4, 3), (6, 7), vec![delete(&[3, 4, 5])]);
        assert_eq!(moved, Some(((3, 0), (3, 7))));
        assert_eq!(changed((4, 3), (5, 7), vec![delete(&[4, 5])]), None);
        // All of it moves.
        let moved = changed((4, 3), (5, 7), vec![move_to(&[4, 5], 0)]);
        assert_eq!(moved, Some(((0, 3), (1, 7))));
        // Another page gets in between, or a part of it is somewhere else.
        assert_eq!(changed((4, 3), (5, 7), vec![move_to(&[0], 5)]), None);
        assert_eq!(changed((4, 3), (6, 7), vec![move_to(&[5], 0)]), None);
    }

    #[test]
    fn a_selection_takes_in_the_pages_that_come_back() {
        let mut s = Selector::default();
        s.select_all(9);
        let (_, moves) = after(9, vec![delete(&[3])]);
        s.rearrange(&moves);
        assert_eq!(ends(&s), Some(((0, 0), (7, usize::MAX))));
        s.rearrange(&back(&moves));
        assert_eq!(ends(&s), Some(((0, 0), (8, usize::MAX))));
    }
}
