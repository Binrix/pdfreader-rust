//! Changing the document: turning pages, and taking that back.
//!
//! The window shows every edit at once, with the pictures it already has. Meanwhile the changed
//! file is worked out, see [`edits`](crate::edits), and the pages are drawn anew from it.

use blatt_doc::{Pages, RotatePages, Rotation};
use blatt_pdf::EditError;
use blatt_view::{Layout, PagePoint, Point, Rect, Revision};

use super::{App, free};
use crate::document;
use crate::edits::{Prepared, Refusal};
use crate::outline::Outline;
use crate::settings::Settings;
use crate::spot::Spot;
use crate::turns::{Turn, turned};
use crate::versions::Version;
use crate::zoom::RowSize;
use crate::{SidebarTab, scroll};

/// What the window remembers about editing.
#[derive(Default)]
pub struct Editing {
    /// Whether the tools are there.
    is_on: bool,
    /// Whether the user has asked for them, and the document is still being read.
    is_wanted: bool,
    /// Whether the sidebar was open, and what it showed, before the thumbnails took its place.
    before: Option<(bool, SidebarTab)>,
    /// The settings before the tools have made the document view smaller.
    settings: Option<Settings>,
}

impl Editing {
    /// Returns what to remember of `settings` for the next start, which begins without the tools.
    ///
    /// The first page is rendered for the view of the last run, so that has to be right.
    pub fn without_tools(&self, settings: Settings) -> Settings {
        let Some(before) = self.settings.filter(|_| self.is_on) else {
            return settings;
        };
        let mut out = settings;
        if self.before.is_some() {
            out.sidebar_open = before.sidebar_open;
            out.sidebar_tab = before.sidebar_tab;
        }
        let window = |s: &Settings| (s.window, s.maximized, s.device_scale);
        if window(&before) == window(&settings) {
            out.view = before.view;
        }
        out
    }
}

/// A page as it was shown before an edit, and as it is now.
struct Changed {
    revision: Revision,
    /// How far the page has been turned with this edit.
    turn: Turn,
}

impl App {
    /// Returns whether the tools for changing the document are there.
    pub(super) fn is_editing(&self) -> bool {
        self.editing.is_on
    }

    /// Shows the tools for changing the document, or hides them.
    pub(super) fn toggle_editing(&mut self) {
        if self.editing.is_on || self.editing.is_wanted {
            return self.stop_editing();
        }
        let Some(document) = &mut self.document else {
            return;
        };
        self.editing.is_wanted = true;
        if document.edits.is_ready() {
            return self.start_editing();
        }
        let source = document.source.clone();
        let outbox = self.outbox.clone();
        document.edits.prepare(source, document.generation, outbox);
    }

    /// Goes on with editing, once it is known whether the document can be changed.
    pub(super) fn editable(&mut self, generation: u64, result: Result<Prepared, Refusal>) {
        let outbox = self.outbox.clone();
        let Some(document) = self.document_of(generation) else {
            return;
        };
        let (renderer, threads) = (document::renderer(), document::render_threads());
        let prepared = document
            .edits
            .prepared(result, generation, renderer, threads, outbox);
        let is_wanted = self.editing.is_wanted;
        match prepared {
            Ok(()) if is_wanted => self.start_editing(),
            Ok(()) => {}
            Err(refusal) => {
                self.editing.is_wanted = false;
                if is_wanted {
                    self.notify(&refusal.to_string());
                }
            }
        }
    }

    fn start_editing(&mut self) {
        let Some(ui) = self.ui.upgrade() else { return };
        self.editing.is_wanted = false;
        self.editing.is_on = true;
        self.editing.settings = Some(self.settings);
        ui.set_editing(true);
        // That is where the pages are to be selected.
        let sidebar = (ui.get_sidebar_open(), ui.get_sidebar_tab());
        if sidebar != (true, SidebarTab::Thumbnails) {
            self.editing.before = Some(sidebar);
            ui.set_sidebar_open(true);
            ui.set_sidebar_tab(SidebarTab::Thumbnails);
        }
        self.view_changed();
        self.show_edits();
        self.show();
    }

    /// Hides the tools. What has been changed stays as it is.
    pub(super) fn stop_editing(&mut self) {
        self.editing.is_wanted = false;
        if !std::mem::take(&mut self.editing.is_on) {
            return;
        }
        self.selected_pages.clear();
        let Some(ui) = self.ui.upgrade() else { return };
        ui.set_editing(false);
        if let Some((is_open, tab)) = self.editing.before.take()
            // Unless the user has chosen something else meanwhile.
            && ui.get_sidebar_tab() == SidebarTab::Thumbnails
        {
            ui.set_sidebar_open(is_open && ui.get_sidebar_open());
            ui.set_sidebar_tab(tab);
        }
        self.view_changed();
        self.show();
    }

    /// Returns the page the user is on.
    pub(super) fn current_page(&self) -> u32 {
        let page = self.document.as_ref().and_then(|document| {
            let (layout, viewport) = document.layout_and_viewport();
            self.scroller.current_page(layout, viewport)
        });
        page.unwrap_or(0)
    }

    /// Takes in a click on a thumbnail. While editing, Ctrl and Shift select pages.
    pub(super) fn click_thumb(&mut self, page: u32, ctrl: bool, shift: bool) {
        let current = self.current_page();
        if self.is_editing() && (ctrl || shift) {
            if shift {
                self.selected_pages.extend(page, current);
            } else {
                self.selected_pages.toggle(page, current);
            }
            self.show_edits();
            return self.show();
        }
        self.selected_pages.click(page);
        self.show_edits();
        self.jump_to_page(page);
    }

    /// Notes which thumbnail the context menu is about.
    pub(super) fn point_at_thumb(&mut self, page: u32) {
        if self.is_editing() {
            self.selected_pages.point_at(page);
            self.show_edits();
            self.show();
        }
    }

    pub fn select_all_pages(&mut self) {
        if let Some(document) = self.document.as_ref().filter(|_| self.editing.is_on) {
            let count = document.viewer.sizes().len() as u32;
            self.selected_pages.select_all(count);
            self.show_edits();
            self.show();
        }
    }

    /// Selects no page any more. Returns `false` if none was selected.
    pub(super) fn deselect_pages(&mut self) -> bool {
        let has_changed = self.selected_pages.clear();
        if has_changed {
            self.show_edits();
            self.show();
        }
        has_changed
    }

    /// Turns the selected pages clockwise, or the current one if none is selected.
    pub(super) fn rotate(&mut self, by: Rotation) {
        if !self.is_editing() {
            return;
        }
        let pages = self.selected_pages.or_current(self.current_page());
        let command = RotatePages::new(pages.into_iter().map(|page| page as usize), by);
        self.edit(|edits| edits.execute(Box::new(command)));
    }

    pub(super) fn undo(&mut self) {
        let changed = self.edit(|edits| edits.undo());
        self.go_to_change(&changed);
    }

    pub(super) fn redo(&mut self) {
        let changed = self.edit(|edits| edits.redo());
        self.go_to_change(&changed);
    }

    /// Goes to the first of the pages that have changed, unless one of them is in view: nobody
    /// should take something back without noticing.
    fn go_to_change(&mut self, changed: &[u32]) {
        let is_seen = self.document.as_ref().is_some_and(|document| {
            let (layout, viewport) = document.layout_and_viewport();
            let mut in_view = layout.pages_in(viewport);
            in_view.any(|page| changed.contains(&page.index))
        });
        if let Some(&first) = changed.first().filter(|_| !is_seen) {
            self.jump_to_page(first);
        }
    }

    /// Carries out an edit, which returns `false` if it has no effect, and shows what it does.
    /// Returns the pages that have changed.
    fn edit(&mut self, edit: impl FnOnce(&mut crate::edits::Edits) -> bool) -> Vec<u32> {
        let Some(document) = &mut self.document else {
            return Vec::new();
        };
        let before = document.edits.pages().clone();
        if edit(&mut document.edits) {
            self.show_changes(&before)
        } else {
            Vec::new()
        }
    }

    /// Brings everything in line with the pages, which were like `before` until now. Returns
    /// those that have changed.
    fn show_changes(&mut self, before: &Pages) -> Vec<u32> {
        let Some(document) = &mut self.document else {
            return Vec::new();
        };
        let changed = changes(before, document.edits.pages(), document.viewer.sizes());
        let is_changed = |page: u32| changed.iter().any(|c| c.revision.page == page);
        let revised: Vec<Revision> = changed.iter().map(|c| c.revision).collect();
        document.edits.revise(revised.iter().map(|r| r.page));

        // What is in the middle of the view stays there, also if its page turns around it.
        let viewer = &mut document.viewer;
        let (layout, viewport) = (viewer.layout(), viewer.viewport());
        let current = self.scroller.current_page(layout, viewport).unwrap_or(0);
        let spot = self.scroller.spot(layout, viewport);
        let middle = layout.to_page(viewport.center()).map(|middle| {
            let changed = changed.iter().find(|c| c.revision.page == middle.page);
            changed.map_or(middle, |c| c.shown(middle))
        });
        let mut sizes = viewer.sizes().to_vec();
        for revision in &revised {
            sizes[revision.page as usize] = revision.size;
        }
        // Fitted pages are to fit again, but nothing happens to them because of others.
        let row = viewer.arrangement().row(current, sizes.len());
        let zoom = RowSize::of(viewer.arrangement(), &sizes, current)
            .filter(|_| row.into_iter().any(is_changed))
            .map_or(viewer.zoom(), |row| self.zoom.zoom(row, self.view));
        let plan = viewer.revise(&revised, zoom, |layout, old| {
            place(layout, old, spot, middle).unwrap_or(old)
        });
        document.render(plan);

        let (layout, viewport) = document.layout_and_viewport();
        self.scroller.stay_on(layout, viewport, current);
        self.origin = Point::new(viewport.x, viewport.y);
        self.arranged = None;
        self.links.forget_positions();
        self.links.trail.forget_corners(is_changed);
        self.highlights.forget_positions();
        self.place_headings();

        // The thumbnail at the top of the list stays there as well.
        if let Some(document) = &mut self.document {
            let thumbs = &mut document.thumbs;
            let offset = self.sidebar.thumb_offset();
            let first = thumbs.pages_in(offset, offset + 1.0).start;
            let top = |thumbs: &crate::thumbs::Thumbs| thumbs.cell(first).map(|c| c.area.y);
            let old = top(thumbs);
            thumbs.revise(&revised);
            if let (Some(old), Some(new)) = (old, top(thumbs)) {
                self.sidebar.follow_thumbs(new - old);
            }
        }
        self.show_edits();
        self.show();
        revised.iter().map(|revision| revision.page).collect()
    }

    /// Brings the headings of the outline in line with how the pages are turned.
    pub(super) fn place_headings(&mut self) {
        let Some(document) = &mut self.document else {
            return;
        };
        let mut outline: Option<Outline> = document.outline.take();
        if let Some(outline) = &mut outline {
            outline.place_headings(|place| {
                let turn = document.turn(place.page);
                // Without a point, the top of the page is meant, whichever that is.
                let (x, y) = place.at?;
                let shown = turn.shown(blatt_text::Point { x, y });
                Some((shown.x, shown.y))
            });
        }
        document.outline = outline;
    }

    /// Draws from the changed file from now on.
    pub(super) fn revised(
        &mut self,
        generation: u64,
        number: u64,
        pages: Pages,
        version: Result<Box<Version>, EditError>,
    ) {
        let Some(document) = self.document_of(generation) else {
            return;
        };
        match version {
            Ok(version) => {
                let old = document.latest.replace(*version);
                document.edits.revised(number, pages);
                let plan = document.viewer.plan();
                document.render(plan);
                #[cfg(feature = "bench")]
                if let Some(bench) = &mut self.bench {
                    bench.revised();
                }
                free(old);
                // The thumbnails want to be drawn as well.
                self.show();
            }
            // There is a later edit, which may work or not.
            Err(_) if number != document.edits.number() => {}
            Err(e) => {
                let before = document.edits.pages().clone();
                if document.edits.withdraw() {
                    self.show_changes(&before);
                    self.notify(&Refusal::Edit(e).to_string());
                }
            }
        }
    }

    /// Brings the window in line with what can be undone and saved, and with the selected pages.
    pub(super) fn show_edits(&mut self) {
        let Some(ui) = self.ui.upgrade() else { return };
        let edits = self.document.as_ref().map(|document| &document.edits);
        ui.set_unsaved(edits.is_some_and(|edits| edits.is_unsaved()));
        ui.set_can_undo(edits.is_some_and(|edits| edits.can_undo()));
        ui.set_can_redo(edits.is_some_and(|edits| edits.can_redo()));
        ui.set_selected_pages(self.selected_pages.len() as i32);
    }
}

impl Changed {
    /// Returns where a place on the page is shown after the edit.
    fn shown(&self, place: PagePoint) -> PagePoint {
        let p = self.turn.shown(blatt_text::Point {
            x: place.x as f32,
            y: place.y as f32,
        });
        PagePoint {
            x: f64::from(p.x),
            y: f64::from(p.y),
            ..place
        }
    }
}

/// Returns the pages that look different, `sizes` being those of the pages `before`.
fn changes(before: &Pages, after: &Pages, sizes: &[blatt_render::Size]) -> Vec<Changed> {
    let pages = before.iter().zip(after.iter()).zip(sizes).zip(0..);
    pages
        .filter(|(((old, new), _), _)| old != new)
        .map(|(((old, new), &size), page)| {
            let by: Rotation = new.rotation.then(old.rotation.inverse());
            let size = turned(size, by);
            Changed {
                revision: Revision {
                    page,
                    size,
                    quarter_turns: by.quarters(),
                },
                turn: Turn::new(by, size),
            }
        })
        .collect()
}

/// Returns the viewport for pages that have changed: at the start of a page if it was there, and
/// otherwise with the same `middle`.
fn place(
    layout: &Layout,
    old: Rect,
    spot: Option<Spot>,
    middle: Option<PagePoint>,
) -> Option<Rect> {
    let spot = spot?;
    if spot.corner.is_none() {
        return spot.viewport(layout, old);
    }
    let middle = middle?;
    let there = layout.from_page(middle)?;
    let row = layout.row_of(middle.page)?.rect;
    let fits = row.width + 2.0 * layout.spacing().gap <= old.width;
    let x = if fits {
        scroll::page_origin(layout, old, middle.page)?.x
    } else {
        there.x - old.width / 2.0
    };
    let y = there.y - old.height / 2.0;
    Some(layout.clamp_to(Rect { x, y, ..old }, middle.page))
}

#[cfg(test)]
mod tests {
    use blatt_doc::History;
    use blatt_render::Size;

    use super::*;

    #[test]
    fn the_next_start_begins_without_the_tools() {
        let before = Settings {
            view: (1000.0, 845.0),
            sidebar_open: false,
            ..Settings::default()
        };
        let now = Settings {
            view: (760.0, 797.0),
            sidebar_open: true,
            zoom: crate::zoom::ZoomMode::FitPage,
            ..before
        };
        let editing = |before_tab| Editing {
            is_on: true,
            before: before_tab,
            settings: Some(before),
            ..Editing::default()
        };
        let kept = editing(Some((false, SidebarTab::Outline))).without_tools(now);
        assert_eq!((kept.view, kept.sidebar_open), (before.view, false));
        assert_eq!(kept.zoom, now.zoom);
        // The view depends on the size of the window.
        let resized = Settings {
            window: (700.0, 700.0),
            ..now
        };
        assert_eq!(editing(None).without_tools(resized), resized);
        assert_eq!(Editing::default().without_tools(now), now);
    }

    const PORTRAIT: Size = Size {
        width: 600.0,
        height: 800.0,
    };

    #[test]
    fn only_pages_that_differ_are_changed() {
        let mut history = History::new(Pages::from_count(4));
        history.execute(Box::new(RotatePages::new([1, 2], Rotation::R270)));
        let before = history.state().clone();
        history.execute(Box::new(RotatePages::new([2, 3], Rotation::R180)));
        let landscape = turned(PORTRAIT, Rotation::R90);
        let sizes = [PORTRAIT, landscape, landscape, PORTRAIT];
        let forth = changes(&before, history.state(), &sizes);
        let all: Vec<_> = forth.iter().map(|c| c.revision.page).collect();
        assert_eq!(all, [2, 3]);
        assert!(forth.iter().all(|c| c.revision.quarter_turns == 2));
        assert_eq!(forth[0].revision.size, landscape);

        let back = changes(history.state(), &Pages::from_count(4), &sizes);
        let turns: Vec<_> = back
            .iter()
            .map(|c| (c.revision.page, c.revision.quarter_turns, c.revision.size))
            .collect();
        assert_eq!(
            turns,
            [(1, 1, PORTRAIT), (2, 3, PORTRAIT), (3, 2, PORTRAIT)]
        );
    }

    #[test]
    fn a_page_turns_around_the_middle_of_the_view() {
        let sizes = [PORTRAIT; 5];
        let old = Layout::new(&sizes, 1.0, 16.0);
        let top = old.page(2).unwrap().rect.y;
        let viewport = old.clamp_viewport(Rect::new(0.0, top + 100.0, 1000.0, 600.0));
        let middle = old.to_page(viewport.center()).unwrap();
        assert_eq!((middle.page, middle.x, middle.y), (2, 300.0, 400.0));

        let mut turned_sizes = sizes;
        turned_sizes[2] = turned(PORTRAIT, Rotation::R90);
        let turn = Turn::new(Rotation::R90, turned_sizes[2]);
        let new = Layout::new(&turned_sizes, 1.0, 16.0);
        let spot = Spot::of(&old, viewport, 2);
        let shown = Changed {
            revision: Revision {
                page: 2,
                size: turned_sizes[2],
                quarter_turns: 1,
            },
            turn,
        }
        .shown(middle);
        let now = place(&new, viewport, Some(spot), Some(shown)).unwrap();
        // The middle of the page was there, and it still is.
        assert_eq!(now.center(), new.page(2).unwrap().rect.center());

        // At its start, a page stays at its start.
        let start = Spot {
            page: 2,
            corner: None,
        };
        let now = place(&new, viewport, Some(start), Some(shown)).unwrap();
        assert_eq!(now.y, new.page(2).unwrap().rect.y - 16.0);
    }
}
