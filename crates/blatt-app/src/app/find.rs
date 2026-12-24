//! The search, and scrolling to its matches.

use blatt_text::SearchQuery;
use blatt_view::{Point, Rect};

use super::{App, free};
use crate::search::{Anchor, Search};

impl App {
    /// Searches for what the user has typed; an empty text ends the search.
    pub fn find(&mut self, text: &str) {
        let Some(query) = SearchQuery::new(text) else {
            return self.end_search();
        };
        let anchor = self.search_anchor();
        let Some(document) = &mut self.document else {
            return;
        };
        let id = document.text.search(query.clone(), anchor.page);
        document.match_reader.begin(id, query);
        let pages = document.viewer.layout().pages().len();
        self.set_search(Some(Search::new(id, pages, anchor)));
        self.show();
    }

    /// Returns where a new search begins: where the last one did or ended, or at
    /// the top of the view if the user has gone elsewhere since.
    fn search_anchor(&self) -> Anchor {
        if self.scroller.is_pinned()
            && let Some(anchor) = self.search_from
        {
            return anchor;
        }
        let Some(document) = &self.document else {
            return Anchor::default();
        };
        let (layout, viewport) = document.layout_and_viewport();
        let top = layout.to_page(Point::new(viewport.x, viewport.y));
        let page = top.map_or(0, |p| p.page);
        // Nothing of the page may be left in view.
        let ends_above = layout
            .page(page)
            .is_some_and(|p| p.rect.bottom() <= viewport.y);
        if ends_above {
            return Anchor {
                page: page + 1,
                y: 0.0,
            };
        }
        Anchor {
            page,
            y: top.map_or(0.0, |p| p.y as f32),
        }
    }

    /// Moves on by this many matches, back if negative.
    pub fn find_step(&mut self, by: i32) {
        if let Some(search) = &mut self.search {
            search.step(i64::from(by));
            search.settle();
            // Even the same match again: the user may have scrolled away from it.
            self.sidebar.matches.follow();
            self.scroll_to_match();
        }
    }

    pub(super) fn end_search(&mut self) {
        if let Some(document) = &self.document {
            document.text.stop_search();
        }
        self.set_search(None);
        self.show();
    }

    pub(super) fn set_search(&mut self, search: Option<Search>) {
        if let Some(old) = std::mem::replace(&mut self.search, search) {
            free(old);
        }
    }

    /// Scrolls to the current match unless it is in view. Returns whether the view has moved.
    pub(super) fn scroll_to_match(&mut self) -> bool {
        let (Some(document), Some(search)) = (&self.document, &self.search) else {
            return false;
        };
        self.search_from = Some(search.next_anchor());
        let rects = search.current_rects().iter().copied();
        let area = rects.reduce(blatt_text::Rect::union);
        if let (Some(hit), Some(area)) = (search.current(), area) {
            let area = Rect::new(
                f64::from(area.x0),
                f64::from(area.y0),
                f64::from(area.width()),
                f64::from(area.height()),
            );
            let (layout, viewport) = document.layout_and_viewport();
            let moved = self.scroller.reveal(layout, viewport, hit.page, area);
            self.move_to(moved);
            moved.is_some()
        } else {
            self.show();
            false
        }
    }
}
