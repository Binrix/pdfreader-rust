//! The list of all matches in the sidebar, and when it is there.

use blatt_text::MatchedText;
use blatt_view::Point;

use super::App;
use crate::keys::ListKey;
use crate::search::Hit;
use crate::{MainWindow, SidebarTab};

/// What the window remembers about the list of matches.
#[derive(Default)]
pub struct MatchesTab {
    /// Whether the sidebar was open, and what it showed, before the list took its place.
    before: Option<(bool, SidebarTab)>,
    /// Whether the user has turned away from the list during this search.
    is_declined: bool,
}

impl App {
    /// Shows the list of matches in the sidebar, or what was there before.
    pub(super) fn show_matches(&mut self, shown: bool) {
        let Some(ui) = self.ui.upgrade() else { return };
        if shown {
            ui.set_sidebar_open(true);
            ui.set_sidebar_tab(SidebarTab::Matches);
        } else {
            self.leave_matches(&ui);
        }
        self.view_changed();
    }

    /// Puts the sidebar back to how it was before the list of matches came.
    fn leave_matches(&mut self, ui: &MainWindow) {
        if ui.get_sidebar_tab() == SidebarTab::Matches {
            let (open, tab) = self.matches_tab.before.take().unwrap_or_default();
            ui.set_sidebar_open(open && ui.get_sidebar_open());
            ui.set_sidebar_tab(tab);
        }
    }

    /// Follows up on a change of the sidebar that began with `old`.
    pub(super) fn sidebar_changed(&mut self, old: (bool, SidebarTab)) {
        let new = self.sidebar.state();
        let matches = SidebarTab::Matches;
        match (old.1 == matches, new.1 == matches) {
            (false, true) => self.matches_tab.before = Some(old),
            (true, false) => {
                self.matches_tab.before = None;
                self.matches_tab.is_declined = true;
            }
            _ => {}
        }
        // The list needs a search, which the next start does not have.
        let (open, tab) = match self.matches_tab.before {
            Some((open, tab)) => (open && new.0, tab),
            None => new,
        };
        self.settings.sidebar_open = open;
        self.settings.sidebar_tab = tab.into();
    }

    /// Searches for what the user has typed, and shows the matches if there is a place for them.
    ///
    /// That is only the case if the sidebar is open: the pages must not move because somebody
    /// searches. It happens once per search, so whoever wants to see the outline can.
    pub(super) fn find_typed(&mut self, text: &str) {
        self.find(text);
        let is_open = self.sidebar.state().0;
        if self.search.is_some() && is_open && !self.matches_tab.is_declined {
            self.show_matches(true);
        }
    }

    /// Ends the search because the search bar has been closed, and the list with it.
    pub(super) fn close_search(&mut self) {
        self.end_search();
        self.show_matches(false);
        self.matches_tab.is_declined = false;
    }

    /// Goes to the match in a row of the list.
    pub(super) fn open_match(&mut self, row: i32) {
        if let Some(hit) = self.sidebar.matches.hit_in_window(row) {
            self.go_to_match(hit);
        }
    }

    /// Goes to a match in view, counted from the first one.
    #[cfg(feature = "bench")]
    pub fn open_nth_match(&mut self, nth: usize) {
        if let Some(&hit) = self.sidebar.matches.hits().get(nth) {
            self.go_to_match(hit);
        }
    }

    /// Makes a match the current one and jumps there. Unlike after going from match to match,
    /// there is a way back: the list leads anywhere in the document.
    fn go_to_match(&mut self, hit: Hit) {
        let Some(search) = &mut self.search else {
            return;
        };
        search.select(hit);
        let view = self.sidebar.view();
        self.sidebar.matches.choose(hit, search, view);
        let here = self.document.as_ref().and_then(|document| {
            let (layout, viewport) = document.layout_and_viewport();
            layout.to_page(Point::new(viewport.x, viewport.y))
        });
        if self.scroll_to_match()
            && let Some(here) = here
        {
            self.links.trail.leave(here);
        }
    }

    /// Carries out a key press in the list.
    pub(super) fn match_key(&mut self, key: ListKey) {
        let Some(search) = &self.search else { return };
        let view = self.sidebar.view();
        match self.sidebar.matches.key(key, search, view) {
            Some(hit) => self.go_to_match(hit),
            None => self.show(),
        }
    }

    /// Notes that the mouse has come to a row of the list, or has left it.
    pub(super) fn point_at_match(&mut self, row: i32, is_there: bool) {
        self.sidebar.matches.point(row, is_there);
    }

    pub(super) fn matched_text_arrived(
        &mut self,
        generation: u64,
        search: u64,
        page: u32,
        text: MatchedText,
    ) {
        let Some(document) = self.document_of(generation) else {
            return;
        };
        document.match_reader.arrived(search, page);
        self.news |= self.sidebar.matches.text_arrived(search, page, text);
    }
}
