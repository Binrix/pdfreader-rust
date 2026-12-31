//! The lists in the sidebar.

use super::App;
use super::motion::{NOTCH, WHEEL_FACTOR};
use crate::MainWindow;
use crate::SidebarTab;
use crate::keys::ListKey;
use crate::sidebar::{self, Goal, Sidebar};

impl App {
    /// Calls `f` with the sidebar and what it shows.
    fn with_sidebar<T>(
        &mut self,
        f: impl FnOnce(&mut Sidebar, sidebar::Contents) -> T,
    ) -> Option<T> {
        let dragged = self.dragged();
        let document = self.document.as_mut()?;
        let (layout, viewport) = document.layout_and_viewport();
        let contents = sidebar::Contents {
            outline: document.outline.as_ref(),
            page: self.scroller.current_page(layout, viewport).unwrap_or(0),
            place: self.scroller.current_place(layout, viewport),
            thumbs: &mut document.thumbs,
            labels: &document.labels,
            search: self.search.as_ref(),
            selected: &self.selected_pages,
            dragged,
        };
        Some(f(&mut self.sidebar, contents))
    }

    pub(super) fn show_sidebar(&mut self, ui: &MainWindow) {
        if !self.scroller.is_pinned() {
            self.sidebar.pin(None);
        }
        let jobs = self.with_sidebar(|sidebar, contents| sidebar.show(ui, contents));
        if let (Some(jobs), Some(document)) = (jobs, &self.document) {
            document.render_thumbs(jobs);
        }
        if let (Some(pages), Some(document)) = (self.sidebar.matches.wanted(), &mut self.document) {
            let map = document.edits.map();
            let pages: Vec<u32> = pages.iter().filter_map(|&page| map.in_file(page)).collect();
            document.match_reader.want(&pages);
        }
    }

    pub fn list_wheel(&mut self, dy: f32) {
        let distance = -f64::from(dy * WHEEL_FACTOR * self.view.scale);
        self.scroll_list(distance, dy.abs() >= NOTCH);
        self.animate();
        self.show();
    }

    /// Scrolls the visible list by a distance in device pixels.
    pub(super) fn scroll_list(&mut self, distance: f64, smooth: bool) {
        self.with_sidebar(|sidebar, contents| sidebar.scroll_by(distance, &contents, smooth));
    }

    pub fn list_scroll_bar(&mut self, position: f32) {
        self.with_sidebar(|sidebar, contents| sidebar.scroll_bar(position, &contents));
        self.show();
    }

    /// Carries out a key press in the visible list. Returns `false` if it means nothing there.
    pub(super) fn list_key(&mut self, key: ListKey, ctrl: bool, shift: bool) -> bool {
        let is_thumbs = self.sidebar.state().1 == SidebarTab::Thumbnails;
        if is_thumbs && self.selection_key(key, ctrl) {
            return true;
        }
        // Only the thumbnails have a use for Ctrl, and only as long as pages can be selected.
        if ctrl && !(is_thumbs && self.is_editing()) || !self.sidebar.takes(key) {
            return false;
        }
        if self.sidebar.shows_matches() {
            self.match_key(key);
            return true;
        }
        let Some(document) = &mut self.document else {
            return false;
        };
        let (layout, viewport) = document.layout_and_viewport();
        let page = self.scroller.current_page(layout, viewport).unwrap_or(0);
        let pages = layout.pages().len() as u32;
        let goal = self.sidebar.key(
            key,
            document.outline.as_mut(),
            &document.thumbs,
            page,
            pages,
        );
        match goal {
            Some(Goal::Page(page)) => self.step_to_thumb(page, ctrl, shift),
            Some(Goal::Entry(entry)) => self.go_to_entry(entry),
            None => self.show(),
        }
        true
    }

    pub(super) fn toggle_entry(&mut self, entry: u32) {
        if let Some(document) = &mut self.document
            && let Some(outline) = &mut document.outline
        {
            self.sidebar.toggle(entry, outline);
        }
        self.show();
    }

    /// Goes where an entry of the outline leads; one that leads nowhere opens or closes.
    pub(super) fn go_to_entry(&mut self, entry: u32) {
        let Some(document) = &self.document else {
            return;
        };
        let place = document
            .outline
            .as_ref()
            .and_then(|o| o.entry(entry))
            .and_then(|e| e.place);
        let Some(place) = place else {
            return self.toggle_entry(entry);
        };
        self.jump_to_place(place, Some(entry));
    }

    /// Shows a tab of the sidebar, or hides the sidebar.
    #[cfg(feature = "bench")]
    pub fn open_sidebar(&mut self, tab: Option<SidebarTab>) {
        if let Some(ui) = self.ui.upgrade() {
            ui.set_sidebar_open(tab.is_some());
            ui.set_sidebar_tab(tab.unwrap_or_default());
        }
        self.view_changed();
    }
}
