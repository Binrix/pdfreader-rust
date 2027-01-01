//! Changing the document: turning pages, and taking an edit back. Those that delete and move pages
//! are in [`pages`](super::pages).
//!
//! The window shows every edit at once, with the pictures it already has. Meanwhile the changed
//! file is worked out, see [`edits`](crate::edits), and the pages are drawn anew from it.

use std::collections::BTreeSet;
use std::sync::Arc;

use blatt_doc::{Annotations, PageRef, Pages, RotatePages, Rotation, State};
use blatt_pdf::EditError;
use blatt_render::Size;
use blatt_view::{Layout, PagePoint, Point, Rect, Revision, Revisions};

use super::{App, free};
use crate::document;
use crate::edits::{Edits, Prepared, Refusal};
use crate::page_map::Moves;
use crate::settings::Settings;
use crate::spot::Spot;
use crate::thumbs::Thumbs;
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
        // Somebody can have asked already, because of a form.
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
            Ok(()) => {
                if is_wanted {
                    self.start_editing();
                }
                self.form_ready();
            }
            Err(refusal) => {
                self.editing.is_wanted = false;
                if is_wanted {
                    self.notify(&refusal.to_string());
                }
                self.form_refused(&refusal);
            }
        }
    }

    fn start_editing(&mut self) {
        let Some(ui) = self.ui.upgrade() else { return };
        self.editing.is_wanted = false;
        let edits = self.document.as_ref().map(|document| &document.edits);
        let allowed = edits.map(Edits::allowed).unwrap_or_default();
        if !allowed.has_tools() {
            return self.notify(&Refusal::Forbidden.to_string());
        }
        self.editing.is_on = true;
        self.editing.settings = Some(self.settings);
        ui.set_editing(true);
        ui.set_may_arrange(allowed.pages);
        ui.set_may_mark(allowed.annotations);
        // That is where the pages are to be selected.
        let sidebar = (ui.get_sidebar_open(), ui.get_sidebar_tab());
        if allowed.pages && sidebar != (true, SidebarTab::Thumbnails) {
            self.editing.before = Some(sidebar);
            ui.set_sidebar_open(true);
            ui.set_sidebar_tab(SidebarTab::Thumbnails);
        }
        self.view_changed();
        // What has been read can be something else now, if the file had to be repaired.
        self.prune_marks();
        self.show_edits();
        self.marks_changed();
    }

    /// Hides the tools. What has been changed stays as it is.
    pub(super) fn stop_editing(&mut self) {
        self.finish_writing();
        self.editing.is_wanted = false;
        if !std::mem::take(&mut self.editing.is_on) {
            return;
        }
        self.selected_pages.clear();
        self.drag = None;
        self.forget_marks();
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

    /// Returns whether the pages can be turned, moved and deleted now.
    pub(super) fn is_arranging(&self) -> bool {
        let edits = self.document.as_ref().map(|document| &document.edits);
        self.is_editing() && edits.is_some_and(|edits| edits.allowed().pages)
    }

    /// Does the same, and tells the user if the document does not allow it.
    pub(super) fn may_arrange(&mut self) -> bool {
        let is_arranging = self.is_arranging();
        if self.is_editing() && !is_arranging {
            self.notify("The author of this document does not allow changing its pages");
        }
        is_arranging
    }

    /// Returns the page the user is on.
    pub(super) fn current_page(&self) -> u32 {
        let page = self.document.as_ref().and_then(|document| {
            let (layout, viewport) = document.layout_and_viewport();
            self.scroller.current_page(layout, viewport)
        });
        page.unwrap_or(0)
    }

    /// Turns the selected pages clockwise, or the current one if none is selected.
    pub(super) fn rotate(&mut self, by: Rotation) {
        if !self.may_arrange() {
            return;
        }
        let pages = self.chosen_pages().into_iter();
        let command = RotatePages::new(pages.map(|page| page as usize), by);
        self.edit(|edits| edits.execute(Box::new(command)));
    }

    pub(super) fn undo(&mut self) {
        let pages = self.edit(|edits| edits.undo());
        self.go_to_change(&pages);
    }

    pub(super) fn redo(&mut self) {
        let pages = self.edit(|edits| edits.redo());
        self.go_to_change(&pages);
    }

    /// Goes to the first of the `pages` that an edit was about, unless one of them is in view:
    /// nobody should take something back without noticing.
    fn go_to_change(&mut self, pages: &[u32]) {
        let is_seen = self.document.as_ref().is_some_and(|document| {
            let (layout, viewport) = document.layout_and_viewport();
            let mut in_view = layout.pages_in(viewport);
            in_view.any(|page| pages.contains(&page.index))
        });
        if let Some(&first) = pages.first().filter(|_| !is_seen) {
            self.jump_to_page(first);
        }
    }

    /// Carries out an edit, which returns `false` if it has no effect, and shows what it does.
    /// Returns the pages that it is about.
    pub(super) fn edit(&mut self, edit: impl FnOnce(&mut Edits) -> bool) -> Vec<u32> {
        // Otherwise, it would be about something that is somewhere else by now.
        self.finish_writing();
        let Some(document) = &mut self.document else {
            return Vec::new();
        };
        let before = document.edits.state().clone();
        if edit(&mut document.edits) {
            self.show_changes(&before)
        } else {
            Vec::new()
        }
    }

    /// Brings everything in line with the document, which was like `before` until now. Returns the
    /// pages that the edit is about.
    fn show_changes(&mut self, before: &State) -> Vec<u32> {
        let Some(document) = &mut self.document else {
            return Vec::new();
        };
        let edits = &document.edits;
        let marked = before.annotations.changed_pages(edits.annotations());
        let marked = marked
            .into_iter()
            .filter_map(|page| edits.map().shown(page));
        let mut marked: BTreeSet<u32> = marked.collect();
        marked.extend(edits.pages_of(before.fields.changed(&edits.state().fields)));
        let after = edits.pages().clone();
        let annotations = &before.annotations;
        let before = &before.pages;
        let moves = Moves::between(before, &after);
        let moves = moves.as_ref();
        if moves.is_none() && *before == after {
            return self.show_marked(annotations, marked);
        }
        let revisions = revisions(before, &after, moves, &marked, &document.file_sizes);
        let changed: BTreeSet<u32> = revisions
            .pages
            .iter()
            .map(|revision| revision.page)
            .chain(moves.into_iter().flat_map(Moves::changed))
            .collect();
        document.edits.revise(changed.iter().copied());

        let viewer = &mut document.viewer;
        let (layout, viewport) = (viewer.layout(), viewer.viewport());
        let old = self.scroller.current_page(layout, viewport).unwrap_or(0);
        let spot = self.scroller.spot(layout, viewport);
        let is_there = moves.is_none_or(|moves| moves.to(old).is_some());
        let current = moves.map_or(old, |moves| moves.nearest(old));
        // What is in the middle of the view stays there, also if its page turns around it.
        let held = spot
            .filter(|spot| is_there && spot.corner.is_some())
            .and_then(|_| Held::find(layout, viewport, old, moves))
            .map(|held| held.revised(&revisions));
        // Fitted pages are to fit again, but nothing happens to them because of others.
        let arrangement = viewer.arrangement();
        let row = |page: u32, pages: &Pages| -> Vec<Option<PageRef>> {
            let row = arrangement.row(page, pages.len());
            row.map(|page| pages.get(page as usize).copied()).collect()
        };
        let zoom = if row(old, before) == row(current, &after) {
            viewer.zoom()
        } else {
            let sizes = sizes(&after, &document.file_sizes);
            let row = RowSize::of(arrangement, &sizes, current);
            row.map_or(viewer.zoom(), |row| self.zoom.zoom(row, self.view))
        };
        let plan = viewer.revise(&revisions, zoom, |layout, old| {
            place(layout, old, current, held).unwrap_or(old)
        });
        document.render(plan);
        document.arrange_navigation();

        let (layout, viewport) = document.layout_and_viewport();
        self.scroller.stay_on(layout, viewport, current);
        self.origin = Point::new(viewport.x, viewport.y);
        self.arranged = None;
        self.forget_resuming();
        self.links.forget_positions();
        self.highlights.forget_positions();
        if let Some(moves) = moves {
            self.rearrange_pages(moves);
        }
        let is_turned = |page| {
            revisions
                .pages
                .iter()
                .any(|r| r.page == page && r.quarter_turns != 0)
        };
        self.links.trail.forget_corners(is_turned);
        let subjects = moves.map_or_else(
            || {
                revisions
                    .pages
                    .iter()
                    .map(|revision| revision.page)
                    .collect()
            },
            Moves::subjects,
        );
        let marked: Vec<u32> = marked.into_iter().collect();
        self.paint_marks(annotations, &marked);
        self.revise_thumbs(&revisions, moves, &subjects);
        self.prune_marks();
        self.show_labels();
        self.show_edits();
        self.show();
        subjects
    }

    /// Does the same if nothing but the annotations of the pages `marked` has changed, which were
    /// like `before`, or what is in their fields. Everything stays where it is.
    pub(super) fn show_marked(&mut self, before: &Annotations, marked: BTreeSet<u32>) -> Vec<u32> {
        let Some(document) = &mut self.document else {
            return Vec::new();
        };
        let marked: Vec<u32> = marked.into_iter().collect();
        document.edits.revise(marked.iter().copied());
        let sizes = document.viewer.sizes();
        let revision = |&page: &u32| Revision {
            page,
            size: sizes[page as usize],
            quarter_turns: 0,
        };
        let revisions = Revisions {
            origins: None,
            pages: marked.iter().map(revision).collect(),
        };
        let zoom = document.viewer.zoom();
        let plan = document.viewer.revise(&revisions, zoom, |_, view| view);
        document.render(plan);
        document.thumbs.revise(&revisions);
        self.paint_marks(before, &marked);
        self.paint_field();
        self.prune_marks();
        self.show_edits();
        self.show();
        marked
    }

    /// Takes everything that the window remembers about its pages to where they are now.
    fn rearrange_pages(&mut self, moves: &Moves) {
        let Some(document) = &mut self.document else {
            return;
        };
        document.page_texts.rearrange(moves);
        let map = document.edits.map();
        if let Some(search) = &mut self.search {
            search.rearrange(Arc::clone(map), moves);
        }
        self.search_from = self.search_from.map(|anchor| anchor.rearranged(moves));
        self.links.trail.rearrange(moves, map);
        self.sidebar.rearrange(moves, self.search.as_ref());
        self.selected_pages.rearrange(moves);
        self.selector.rearrange(moves);
        self.marked.clear();
        self.mouse = None;
        self.drag = None;
        // Those that are still missing are asked for by their new places.
        self.wanted_texts.clear();
    }

    /// Brings the thumbnails in line with an edit about the pages `subjects`. The uppermost one of
    /// the others in view stays where it is.
    fn revise_thumbs(&mut self, revisions: &Revisions, moves: Option<&Moves>, subjects: &[u32]) {
        let Some(document) = &mut self.document else {
            return;
        };
        let thumbs = &mut document.thumbs;
        let offset = self.sidebar.thumb_offset();
        let place = |page: u32| moves.map_or(Some(page), |moves| moves.to(page));
        let in_view = thumbs.pages_in(offset, offset + self.sidebar.view().height);
        let mut others = in_view.filter_map(|page| Some((page, place(page)?)));
        let is_other = |page: &u32| moves.is_none() || !subjects.contains(page);
        let kept = others.find(|(_, page)| is_other(page));
        let top = |thumbs: &Thumbs, page| thumbs.cell(page).map(|cell| cell.area.y);
        let old = kept.and_then(|(page, _)| top(thumbs, page));
        thumbs.revise(revisions);
        let new = kept.and_then(|(_, page)| top(thumbs, page));
        if let (Some(old), Some(new)) = (old, new) {
            self.sidebar.follow_thumbs(new - old);
        }
    }

    /// Draws from the changed file from now on.
    pub(super) fn revised(
        &mut self,
        generation: u64,
        number: u64,
        state: State,
        version: Result<Box<Version>, EditError>,
    ) {
        let Some(document) = self.document_of(generation) else {
            return;
        };
        match version {
            Ok(version) => {
                let old = document.latest.replace(*version);
                document.edits.revised(number, state);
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
                let before = document.edits.state().clone();
                if document.edits.withdraw() {
                    self.show_changes(&before);
                    self.changes_withdrawn();
                    self.notify(&Refusal::Edit(e).to_string());
                } else {
                    // Only the pictures of some fields were to be drawn, and the pages stay as they are.
                    document.edits.revised(number, before);
                    let plan = document.viewer.plan();
                    document.render(plan);
                }
            }
        }
    }

    /// Brings the window in line with what can be undone and saved, and with the selected pages.
    pub(super) fn show_edits(&mut self) {
        let Some(ui) = self.ui.upgrade() else { return };
        let edits = self.document.as_ref().map(|document| &document.edits);
        let has_draft = self.has_field_draft();
        ui.set_unsaved(has_draft || edits.is_some_and(|edits| edits.is_unsaved()));
        ui.set_can_undo(edits.is_some_and(|edits| edits.can_undo()));
        ui.set_can_redo(edits.is_some_and(|edits| edits.can_redo()));
        ui.set_selected_pages(self.selected_pages.len() as i32);
        self.show_mark_tools();
    }
}

/// A point of a page that keeps its place in the view.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Held {
    at: PagePoint,
    /// Where that is, from the upper left corner of the view.
    in_view: Point,
}

impl Held {
    /// Chooses what is in the middle of the view, or what is closest to it on the `current` page
    /// if the page in the middle goes. The result has the page where `moves` takes it.
    fn find(layout: &Layout, view: Rect, current: u32, moves: Option<&Moves>) -> Option<Self> {
        let place = |page: u32| moves.map_or(Some(page), |moves| moves.to(page));
        let mut point = view.center();
        let mut at = layout.to_page(point)?;
        if place(at.page).is_none() {
            let slot = layout.page(current)?;
            point.y = point.y.clamp(slot.rect.y, slot.rect.bottom());
            at = PagePoint {
                page: current,
                x: (point.x - slot.rect.x) / slot.scale_x,
                y: (point.y - slot.rect.y) / slot.scale_y,
            };
        }
        at.page = place(at.page)?;
        Some(Self {
            at,
            in_view: Point::new(point.x - view.x, point.y - view.y),
        })
    }

    /// Returns the same point of the page after that has been turned.
    fn revised(self, revisions: &Revisions) -> Self {
        let is_same = |revision: &&Revision| revision.page == self.at.page;
        let Some(revision) = revisions.pages.iter().find(is_same) else {
            return self;
        };
        let turn = Turn::new(
            Rotation::from_quarters(revision.quarter_turns),
            revision.size,
        );
        let p = turn.shown(blatt_text::Point {
            x: self.at.x as f32,
            y: self.at.y as f32,
        });
        let at = PagePoint {
            x: f64::from(p.x),
            y: f64::from(p.y),
            ..self.at
        };
        Self { at, ..self }
    }
}

/// Returns the sizes of `pages`; `in_file` has those of the opened file.
fn sizes(pages: &Pages, in_file: &[Size]) -> Vec<Size> {
    pages.iter().map(|page| size(page, in_file)).collect()
}

fn size(page: &PageRef, in_file: &[Size]) -> Size {
    let size = in_file.get(page.source as usize).copied();
    turned(size.unwrap_or(document::FALLBACK_PAGE), page.rotation)
}

/// Compares the pages before and after an edit, `moves` being where they have gone. Those that are
/// `marked` have other annotations.
fn revisions(
    before: &Pages,
    after: &Pages,
    moves: Option<&Moves>,
    marked: &BTreeSet<u32>,
    in_file: &[Size],
) -> Revisions {
    let revision = |(page, new): (u32, &PageRef)| {
        let from = moves.map_or(Some(page), |moves| moves.origin(page));
        let old = from.and_then(|from| before.get(from as usize));
        let by = old.map_or(Rotation::R0, |old| {
            new.rotation.then(old.rotation.inverse())
        });
        // Of a page that comes back, nobody knows the size.
        let has_changed = old != Some(new) || marked.contains(&page);
        has_changed.then(|| Revision {
            page,
            size: size(new, in_file),
            quarter_turns: by.quarters(),
        })
    };
    Revisions {
        origins: moves.map(|moves| moves.origins().to_vec()),
        pages: (0..).zip(after.iter()).filter_map(revision).collect(),
    }
}

/// Returns the viewport for pages that have changed: with the same point where it was, or at the
/// start of the `current` page if there is none to hold.
fn place(layout: &Layout, old: Rect, current: u32, held: Option<Held>) -> Option<Rect> {
    let Some(Held { at, in_view }) = held else {
        let start = Spot {
            page: current,
            corner: None,
        };
        return start.viewport(layout, old);
    };
    let there = layout.from_page(at)?;
    let row = layout.row_of(at.page)?.rect;
    let fits = row.width + 2.0 * layout.spacing().gap <= old.width;
    let x = if fits {
        scroll::page_origin(layout, old, at.page)?.x
    } else {
        there.x - in_view.x
    };
    let y = there.y - in_view.y;
    Some(layout.clamp_to(Rect { x, y, ..old }, at.page))
}

#[cfg(test)]
mod tests {
    use blatt_doc::{DeletePages, History, MovePages};

    use super::*;
    use crate::page_map::tests::{after, delete, move_to};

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

    const LANDSCAPE: Size = Size {
        width: 800.0,
        height: 600.0,
    };

    /// Compares two states of a file with four pages, one of which is lying on its side.
    fn compared(before: &Pages, after: &Pages) -> Revisions {
        let sizes = [PORTRAIT, LANDSCAPE, PORTRAIT, PORTRAIT];
        let moves = Moves::between(before, after);
        revisions(before, after, moves.as_ref(), &BTreeSet::new(), &sizes)
    }

    fn summary(revisions: &Revisions) -> Vec<(u32, u8, Size)> {
        let pages = revisions.pages.iter();
        pages.map(|r| (r.page, r.quarter_turns, r.size)).collect()
    }

    #[test]
    fn only_pages_that_differ_are_revised() {
        let mut history = History::new(Pages::from_count(4));
        history.execute(Box::new(RotatePages::new([1, 2], Rotation::R270)));
        let before = history.state().clone();
        history.execute(Box::new(RotatePages::new([2, 3], Rotation::R180)));
        let forth = compared(&before, history.state());
        assert_eq!(forth.origins, None);
        assert_eq!(summary(&forth), [(2, 2, LANDSCAPE), (3, 2, PORTRAIT)]);
        let back = compared(history.state(), &Pages::from_count(4));
        assert_eq!(
            summary(&back),
            [(1, 1, LANDSCAPE), (2, 3, PORTRAIT), (3, 2, PORTRAIT)]
        );
    }

    #[test]
    fn a_page_that_has_moved_looks_the_same() {
        let mut history = History::new(Pages::from_count(4));
        history.execute(Box::new(RotatePages::new([1], Rotation::R90)));
        let before = history.state().clone();
        history.execute(Box::new(MovePages::new([1], 0)));
        history.execute(Box::new(DeletePages::new([2])));
        let forth = compared(&before, history.state());
        assert_eq!(forth.origins, Some(vec![Some(1), Some(0), Some(3)]));
        assert_eq!(forth.pages, []);
        // A page that comes back has a size, as it was turned.
        let back = compared(history.state(), &before);
        assert_eq!(back.origins, Some(vec![Some(1), Some(0), None, Some(2)]));
        assert_eq!(summary(&back), [(2, 0, PORTRAIT)]);
        // Taking everything back at once turns it as well.
        let all = compared(history.state(), &Pages::from_count(4));
        assert_eq!(summary(&all), [(1, 3, LANDSCAPE), (2, 0, PORTRAIT)]);
    }

    #[test]
    fn a_page_with_other_annotations_is_revised_wherever_it_has_gone() {
        let sizes = [PORTRAIT, LANDSCAPE, PORTRAIT];
        let before = Pages::from_count(3);
        let mut history = History::new(before.clone());
        history.execute(Box::new(MovePages::new([0], 3)));
        let after = history.state();
        let moves = Moves::between(&before, after);
        let marked = BTreeSet::from([0]);
        let found = revisions(&before, after, moves.as_ref(), &marked, &sizes);
        assert_eq!(summary(&found), [(0, 0, LANDSCAPE)]);
    }

    #[test]
    fn a_page_turns_around_the_middle_of_the_view() {
        let sizes = [PORTRAIT; 5];
        let old = Layout::new(&sizes, 1.0, 16.0);
        let top = old.page(2).unwrap().rect.y;
        let viewport = old.clamp_viewport(Rect::new(0.0, top + 100.0, 1000.0, 600.0));
        let held = Held::find(&old, viewport, 2, None).unwrap();
        assert_eq!((held.at.page, held.at.x, held.at.y), (2, 300.0, 400.0));

        let mut turned_sizes = sizes;
        turned_sizes[2] = LANDSCAPE;
        let new = Layout::new(&turned_sizes, 1.0, 16.0);
        let held = held.revised(&Revisions {
            origins: None,
            pages: vec![Revision {
                page: 2,
                size: LANDSCAPE,
                quarter_turns: 1,
            }],
        });
        let now = place(&new, viewport, 2, Some(held)).unwrap();
        // The middle of the page was there, and it still is.
        assert_eq!(now.center(), new.page(2).unwrap().rect.center());

        // At its start, a page stays at its start.
        let now = place(&new, viewport, 2, None).unwrap();
        assert_eq!(now.y, new.page(2).unwrap().rect.y - 16.0);
    }

    #[test]
    fn what_is_read_stays_where_it_is_when_other_pages_go() {
        let layout = |count| Layout::new(&vec![PORTRAIT; count], 1.0, 16.0);
        let old = layout(6);
        // The upper part of page 3 is at the bottom, and page 2 in the middle.
        let bottom = old.page(3).unwrap().rect.y + 100.0;
        let viewport = Rect::new(0.0, bottom - 600.0, 1000.0, 600.0);
        let top = |layout: &Layout, page, view: Rect| layout.page(page).unwrap().rect.y - view.y;
        let shown = |commands, current: u32, new: u32| {
            let (map, moves) = after(6, commands);
            let new_layout = layout(map.len());
            let held = Held::find(&old, viewport, current, Some(&moves));
            let now = place(&new_layout, viewport, new, held).unwrap();
            (top(&old, current, viewport), top(&new_layout, new, now))
        };
        let (before, now) = shown(vec![delete(&[0])], 2, 1);
        assert_eq!(before, now);
        // The one in the middle goes, and the user has been on the one below it.
        let (before, now) = shown(vec![delete(&[2])], 3, 2);
        assert_eq!(before, now);
        let (before, now) = shown(vec![move_to(&[2], 5)], 2, 4);
        assert_eq!(before, now);
    }
}
