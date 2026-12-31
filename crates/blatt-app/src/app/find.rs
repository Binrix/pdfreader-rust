//! The search, and scrolling to its matches.

use std::sync::Arc;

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
        let map = Arc::clone(document.edits.map());
        let id = document
            .text
            .search(query.clone(), map.pages_from(anchor.page));
        document.match_reader.begin(id, query);
        self.set_search(Some(Search::new(id, map, anchor)));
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
        let Some(row) = top.and_then(|top| layout.row_of(top.page)) else {
            return Anchor::default();
        };
        let mut in_view = row.pages.clone().filter_map(|page| layout.page(page));
        match in_view.find(|slot| slot.rect.intersects(&viewport)) {
            Some(slot) => Anchor {
                page: slot.index,
                y: ((viewport.y - slot.rect.y) / slot.scale_y) as f32,
                turn: document.turn(slot.index),
            },
            // Nothing of these pages is left in view.
            None if viewport.y >= row.rect.bottom() => Anchor {
                page: row.pages.end,
                ..Anchor::default()
            },
            None => Anchor {
                page: row.pages.start,
                y: ((viewport.y - row.rect.y) / f64::from(layout.scale())) as f32,
                turn: document.turn(row.pages.start),
            },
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
        let Some(search) = &self.search else {
            return false;
        };
        self.search_from = Some(search.next_anchor());
        if let Some((page, area)) = self.current_match() {
            self.reveal(page, area)
        } else {
            self.show();
            false
        }
    }

    /// Returns the page of the current match and its area there in points, as it is shown.
    pub(super) fn current_match(&self) -> Option<(u32, Rect)> {
        let search = self.search.as_ref()?;
        let page = search.current()?.page;
        let rects = search.current_rects().iter().copied();
        let turn = self.document.as_ref()?.turn(page);
        let area = turn.area_shown(&rects.reduce(blatt_text::Rect::union)?);
        let area = Rect::new(
            f64::from(area.x0),
            f64::from(area.y0),
            f64::from(area.width()),
            f64::from(area.height()),
        );
        Some((page, area))
    }

    /// Scrolls to an area of a page unless it is in view. Returns whether the view has moved.
    pub(super) fn reveal(&mut self, page: u32, area: Rect) -> bool {
        let fitted = self.fit_row(page);
        let Some(document) = &self.document else {
            return false;
        };
        let (layout, viewport) = document.layout_and_viewport();
        let moved = self.scroller.reveal(layout, viewport, page, area);
        self.move_to(moved);
        fitted || moved.is_some()
    }
}
