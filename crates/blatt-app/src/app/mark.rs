//! Marking text, and selecting, recoloring and deleting markings and notes. Putting notes on a page,
//! reading and writing is in [`note`](super::note).
//!
//! There are two ways to mark: with a tool in the hand, every passage that the mouse goes over is
//! marked. Without one, the text that is selected already is.

use std::collections::HashSet;
use std::ops::Range;
use std::rc::Rc;
use std::sync::Arc;

use blatt_doc::{
    AddAnnotations, AnnotationId, Annotations, DeleteAnnotations, EditAnnotations, NewAnnotation,
};
use blatt_pdf::{Annotation, Markup, MarkupKind, Quad};
use blatt_render::TileGrid;
use blatt_view::{PagePoint, PixelBuffer, Rect};
use slint::{Color, Model, ModelRc, VecModel};

use super::App;
use super::note::{NoteDrag, Writing};
use super::save::Lost;
use super::select::in_pages;
use crate::document::Opened;
use crate::marking::{self, LineReader, Lines};
use crate::marks::{self, Ink, Mark, Tool};
use crate::rows;
use crate::selection::Span;
use crate::touch::{Projection, Touch, strokes};
use crate::turns::Turn;
use crate::{Area, MarkTool, Swatch};

/// Distance between a selected marking and the frame around it, in logical pixels.
const FRAME: f64 = 4.0;
/// Width and height in which a click hits a note, however small it is, in logical pixels.
const TARGET: f64 = 24.0;

/// What the window remembers about markings and notes.
#[derive(Default)]
pub struct Marking {
    /// What the user has in hand.
    tool: Option<Tool>,
    /// The selected markings and notes. Those on deleted pages are not among them.
    pub(super) chosen: Vec<AnnotationId>,
    /// The one under the mouse, or where it was when the context menu opened.
    pub(super) hovered: Option<AnnotationId>,
    /// Where that is in the opened file.
    pub(super) pointed: Option<PagePoint>,
    /// What the user is writing.
    pub(super) writing: Option<Writing>,
    /// The note that the mouse is about to move.
    pub(super) dragged: Option<NoteDrag>,
    /// The edit that has moved a note with a key. Together with the next ones it is one step.
    pub(super) nudged: Option<u64>,
    /// Whether the passage that the mouse has gone over is to be marked once its text is there, and
    /// how many clicks have selected it.
    is_waiting: bool,
    /// The passage whose lines are being read.
    reading: Option<Reading>,
    reader: LineReader,
    /// The edit that has marked a word because of a double click. With a third click the user
    /// means the whole line.
    word: Option<u64>,
    /// Whether the last thing the user has done is to delete a marking with a key. Pressed once
    /// more, the key must not delete a page.
    has_deleted: bool,
}

/// A passage that will be marked.
#[derive(Debug, Clone, Copy)]
struct Reading {
    passage: u64,
    kind: MarkupKind,
    /// Whether the markings are to be selected afterwards.
    chooses: bool,
}

impl Marking {
    pub fn tool(&self) -> Option<Tool> {
        self.tool
    }

    /// Returns how the user marks text.
    fn kind(&self) -> Option<MarkupKind> {
        match self.tool? {
            Tool::Mark(kind) => Some(kind),
            Tool::Note => None,
        }
    }

    /// Forgets that the last thing was to delete a marking.
    pub fn goes_on(&mut self) {
        self.has_deleted = false;
    }
}

/// Returns the color of an ink as the window needs it.
pub(super) fn color(rgb: [u8; 3]) -> Color {
    let [red, green, blue] = rgb;
    Color::from_rgb_u8(red, green, blue)
}

impl App {
    /// Returns whether the document lets the user change annotations, and tells them if not.
    pub(super) fn may_mark(&mut self) -> bool {
        let edits = self.document.as_ref().map(|document| &document.edits);
        let is_allowed = edits.is_some_and(|edits| edits.allowed().annotations);
        if !is_allowed {
            self.notify(
                "The author of this document does not allow marking its text or adding notes",
            );
        }
        is_allowed
    }

    /// Marks the selected text. If there is none, takes the tool for it in hand, or lays it aside.
    pub(super) fn mark(&mut self, kind: MarkupKind) {
        if !self.is_editing() || !self.may_mark() {
            return;
        }
        if let Some(span) = self.selector.span() {
            return self.mark_span(kind, span, true);
        }
        let tool = Some(Tool::Mark(kind));
        self.take_tool(tool.filter(|tool| self.marking.tool != Some(*tool)));
    }

    pub(super) fn take_tool(&mut self, tool: Option<Tool>) {
        self.marking.tool = tool;
        self.marking.chosen.clear();
        self.marking.is_waiting = false;
        self.marks_changed();
    }

    /// Marks a passage, whose text need not have been read yet.
    fn mark_span(&mut self, kind: MarkupKind, span: Span, chooses: bool) {
        let Some(document) = &self.document else {
            return;
        };
        let pages = span.start.page..=span.end.page;
        let map = document.edits.map();
        let known: Vec<_> = document.page_texts.in_range(pages.clone()).collect();
        if known.len() == pages.clone().count() {
            let lines = known.iter().filter_map(|(page, text)| {
                let lines = marking::lines(span, *page, text)?;
                Some((map.in_file(*page)?, lines))
            });
            let lines = lines.collect();
            return self.add_marks(kind, lines, chooses);
        }
        let (source, map) = (Arc::clone(&document.source), Arc::clone(map));
        let outbox = self.outbox.clone();
        let reader = &mut self.marking.reader;
        let passage = reader.read(source, map, span, known, outbox);
        self.marking.reading = Some(Reading {
            passage,
            kind,
            chooses,
        });
        let count = pages.end() - pages.start() + 1;
        let text = format!("Marking {} … Press Esc to cancel", in_pages(count));
        self.show_notice(&text, None);
    }

    /// Marks a passage, now that its lines have been read.
    pub(super) fn lines_arrived(&mut self, passage: u64, lines: Vec<Lines>) {
        let reading = &mut self.marking.reading;
        if let Some(reading) = reading.take_if(|reading| reading.passage == passage) {
            self.show_notice("", None);
            self.add_marks(reading.kind, lines, reading.chooses);
        }
    }

    /// Gives up marking a passage that is still being read. Returns `false` if there is none.
    pub(super) fn stop_marking(&mut self) -> bool {
        self.marking.reader.cancel();
        let was_reading = self.marking.reading.take().is_some();
        if was_reading {
            self.show_notice("", None);
        }
        was_reading
    }

    fn add_marks(&mut self, kind: MarkupKind, lines: Vec<Lines>, chooses: bool) {
        self.selector.clear();
        // It was no click.
        self.links.forget_click();
        if lines.is_empty() {
            self.notify("There is no text here that could be marked");
            return self.marks_changed();
        }
        let tool = Tool::Mark(kind);
        let color = self.settings.inks.get(tool).rgb(tool);
        let new = |(page, areas): (u32, Arc<[Quad]>)| NewAnnotation {
            page,
            annotation: Annotation::Markup(Markup::new(kind, areas, color)),
        };
        let command = AddAnnotations::new(lines.into_iter().map(new));
        let first = self
            .document
            .as_ref()
            .map_or(0, |document| document.edits.annotations().next_number());
        self.edit(|edits| edits.execute(Box::new(command)));
        if let Some(document) = self.document.as_ref().filter(|_| chooses) {
            let end = document.edits.annotations().next_number();
            self.marking.chosen = (first..end).map(AnnotationId::New).collect();
        }
        self.marks_changed();
    }

    /// Marks what the mouse has gone over, now that its button has gone up, if there is a tool in
    /// hand. Returns `false` if there is none, or if it was a click.
    ///
    /// If the text has not been read yet, nobody knows, and it is marked later.
    pub(super) fn use_tool(&mut self, has_moved: bool) -> bool {
        self.marking.is_waiting = self.marking.kind().is_some();
        let has_marked = self.go_on_marking();
        let was_nothing = self.marking.kind().is_some() && !has_marked && !self.marking.is_waiting;
        if was_nothing && has_moved {
            self.notify("There is no text here that could be marked");
        }
        has_marked
    }

    /// Goes on with that as soon as the text is there. Returns whether something has been marked.
    pub(super) fn go_on_marking(&mut self) -> bool {
        let Some(document) = self.document.as_ref().filter(|_| self.marking.is_waiting) else {
            return false;
        };
        self.selector.follow(&document.page_texts);
        if !self.selector.is_settled() {
            return false;
        }
        self.marking.is_waiting = false;
        let (Some(kind), Some(span)) = (self.marking.kind(), self.selector.span()) else {
            return false;
        };
        let clicks = self.selector.clicks();
        let before = self.last_edit();
        self.mark_span(kind, span, false);
        let after = self.last_edit();
        self.marking.word = after.filter(|_| clicks == 2 && after != before);
        true
    }

    /// Takes back the marking of a word, because a third click in a row selects the whole line.
    pub(super) fn forget_marked_word(&mut self, is_repeated: bool) {
        let word = self.marking.word.take().filter(|_| is_repeated);
        if word.is_some() && word == self.last_edit() {
            self.edit(|edits| edits.take_back());
        }
    }

    pub(super) fn last_edit(&self) -> Option<u64> {
        self.document.as_ref().map(|d| d.edits.number())
    }

    /// Returns the topmost marking or note at a place in the opened file, which `place` gives with
    /// the page of the window. Without the tools, only those count that have something to read.
    pub(super) fn mark_at(&self, place: PagePoint) -> Option<AnnotationId> {
        let document = self.document.as_ref()?;
        let edits = &document.edits;
        let mut marks = edits.marks(edits.map().in_file(place.page)?);
        if !self.is_editing() {
            marks.retain(Mark::is_readable);
        }
        let slot = document.viewer.layout().page(place.page)?;
        let least = TARGET * f64::from(self.view.scale) / slot.scale_x;
        marks::at(&marks, place.x as f32, place.y as f32, least as f32).map(|mark| mark.id)
    }

    /// Selects the marking that has been clicked, or none if there is none.
    pub(super) fn click_mark(&mut self, pressed: PagePoint, released: PagePoint) {
        let mark = self.mark_at(pressed);
        let mark = mark.filter(|mark| self.mark_at(released) == Some(*mark));
        self.choose_marks(mark.into_iter().collect());
    }

    pub(super) fn choose_marks(&mut self, marks: Vec<AnnotationId>) {
        if self.marking.chosen != marks {
            self.marking.chosen = marks;
            self.marks_changed();
        }
    }

    /// Selects no marking any more. Returns `false` if none was selected.
    pub(super) fn leave_marks(&mut self) -> bool {
        let had_any = !self.marking.chosen.is_empty();
        self.choose_marks(Vec::new());
        had_any
    }

    /// Lays the tool aside. Returns `false` if there was none in hand.
    pub(super) fn leave_tool(&mut self) -> bool {
        let had_any = self.marking.tool.is_some();
        if had_any {
            self.take_tool(None);
        }
        had_any
    }

    /// Forgets everything about markings, because there are no tools for them any more.
    pub(super) fn forget_marks(&mut self) {
        self.stop_marking();
        self.marking = Marking {
            reader: std::mem::take(&mut self.marking.reader),
            ..Marking::default()
        };
        self.marks_changed();
    }

    /// Returns the markings with these ids that the document still has, each with the page of the
    /// window that it is on.
    pub(super) fn marks_of(&self, ids: &[AnnotationId]) -> Vec<(u32, Mark<'_>)> {
        self.marks_of_pages(ids, &(0..u32::MAX))
    }

    /// Does the same for a few `pages` of the window.
    fn marks_of_pages(&self, ids: &[AnnotationId], pages: &Range<u32>) -> Vec<(u32, Mark<'_>)> {
        let Some(document) = self.document.as_ref().filter(|_| !ids.is_empty()) else {
            return Vec::new();
        };
        let edits = &document.edits;
        let page = |id: &AnnotationId| match id {
            AnnotationId::InFile { page, .. } => Some(*page),
            AnnotationId::New(number) => Some(edits.annotations().get_added(*number)?.page),
        };
        let mut found: Vec<(u32, u32)> = ids
            .iter()
            .filter_map(|id| {
                let source = page(id)?;
                Some((edits.map().shown(source)?, source))
            })
            .filter(|(page, _)| pages.contains(page))
            .collect();
        found.sort_unstable();
        found.dedup();
        let ids: HashSet<AnnotationId> = ids.iter().copied().collect();
        let mut marks = Vec::new();
        for (page, source) in found {
            let on_page = edits.marks(source).into_iter();
            let chosen = on_page.filter(|mark| ids.contains(&mark.id));
            marks.extend(chosen.map(|mark| (page, mark)));
        }
        marks
    }

    /// Chooses a color: for the selected markings, and for the tool that makes such ones.
    pub(super) fn pick_ink(&mut self, ink: Ink) {
        if !self.is_editing() {
            return;
        }
        let chosen = self.marks_of(&self.marking.chosen);
        let tools = chosen.iter().map(|(_, mark)| mark.tool());
        let tools: Vec<Tool> = tools.chain(self.tool_in_use()).collect();
        let free = chosen.iter().filter(|(_, mark)| !mark.is_locked());
        let colors: Vec<_> = free
            .map(|(_, mark)| (mark.id, mark.annotation.color(), ink.rgb(mark.tool())))
            .filter(|(_, old, new)| old != new)
            .map(|(id, _, new)| (id, new))
            .collect();
        let is_locked = !chosen.is_empty() && chosen.iter().all(|(_, mark)| mark.is_locked());
        if is_locked {
            let what = word(chosen.iter().map(|(_, mark)| mark));
            return self.notify(&format!("This {what} is locked and cannot be changed"));
        }
        for tool in tools {
            self.settings.inks.set(tool, ink);
        }
        if !colors.is_empty() && self.may_mark() {
            let command = EditAnnotations::recolor(colors);
            self.edit(|edits| edits.execute(Box::new(command)));
        }
        self.marks_changed();
    }

    /// Deletes what is selected: markings, or else pages. Whoever works on markings does not mean
    /// the page that happens to be in view.
    pub(super) fn delete(&mut self) {
        let has_tool = self.marking.tool.is_some() && self.selected_pages.len() == 0;
        if !self.marking.chosen.is_empty() {
            self.delete_marks(self.marking.chosen.clone());
            self.marking.has_deleted = true;
        } else if has_tool || self.marking.has_deleted {
            self.notify("No marking is selected");
        } else {
            self.delete_pages();
        }
    }

    /// Deletes the selected markings, or the one that the context menu is about.
    pub(super) fn delete_mark(&mut self) {
        let hovered = self.marking.hovered.into_iter();
        let ids = match hovered.clone().next() {
            Some(id) if !self.marking.chosen.contains(&id) => hovered.collect(),
            _ => self.marking.chosen.clone(),
        };
        self.delete_marks(ids);
    }

    /// Selects the marking that the context menu is about.
    pub(super) fn select_mark(&mut self) {
        if let Some(id) = self.marking.hovered {
            self.selector.clear();
            self.choose_marks(vec![id]);
        }
    }

    /// Deletes markings and notes. If comments would go with them, the user is asked first.
    pub(super) fn delete_marks(&mut self, ids: Vec<AnnotationId>) {
        let marks = self.marks_of(&ids);
        if marks.is_empty() {
            return;
        }
        if marks.iter().any(|(_, mark)| mark.is_locked()) {
            let what = word(marks.iter().map(|(_, mark)| mark));
            return self.notify(&format!("This {what} is locked and cannot be deleted"));
        }
        let are_notes = marks.iter().all(|(_, mark)| mark.is_note());
        let mut comments: Vec<String> = Vec::new();
        for comment in marks.iter().flat_map(|(_, mark)| mark.losses()) {
            if !comments.iter().any(|other| other == comment) {
                comments.push(comment.to_owned());
            }
        }
        if !self.may_mark() {
            return;
        }
        if comments.is_empty() {
            self.delete_marks_now(ids);
        } else {
            self.ask_about_comments(Lost { ids, are_notes }, &comments);
        }
    }

    pub(super) fn delete_marks_now(&mut self, ids: Vec<AnnotationId>) {
        let command = DeleteAnnotations::new(ids);
        self.edit(|edits| edits.execute(Box::new(command)));
        self.marks_changed();
    }

    /// Selects the next marking or note of the document, or the previous one, and goes there.
    /// Without the tools, only those count that have something to read.
    pub(super) fn step_mark(&mut self, is_forward: bool) {
        let is_editing = self.is_editing();
        let Some(document) = &self.document else {
            return;
        };
        let edits = &document.edits;
        let count = edits.map().len() as u32;
        let current = self.marks_of(&self.marking.chosen);
        let current = match is_forward {
            true => current.last(),
            false => current.first(),
        };
        let current = current.map(|(page, mark)| (*page, mark.id));
        let on_page = |page: u32| -> Vec<AnnotationId> {
            let source = edits.map().in_file(page);
            let marks = source.map_or(Vec::new(), |source| edits.marks(source));
            let marks = marks.iter().filter(|mark| is_editing || mark.is_readable());
            marks.map(|mark| mark.id).collect()
        };
        let start = current.map_or(self.current_page(), |(page, _)| page);
        // All the way round, and at last the other ones on the first page.
        let pages = (0..=count).map(|step| match is_forward {
            true => (start + step) % count,
            false => (start + count - step) % count,
        });
        let found = pages.enumerate().find_map(|(nth, page)| {
            let mut ids = on_page(page);
            if !is_forward {
                ids.reverse();
            }
            let at = current.filter(|(other, _)| nth == 0 && *other == page);
            let skip = at.and_then(|(_, id)| ids.iter().position(|other| *other == id));
            ids.into_iter().nth(skip.map_or(0, |skip| skip + 1))
        });
        let Some(id) = found else {
            return self.notify(match is_editing {
                true => "There are no markings or notes in this document",
                false => "There are no notes or comments in this document",
            });
        };
        self.selector.clear();
        self.choose_marks(vec![id]);
        let place = self
            .marks_of(&[id])
            .first()
            .and_then(|(page, mark)| Some((*page, mark.annotation.bounds()?)));
        if let (Some((page, area)), Some(document)) = (place, &self.document) {
            let area = document.turn(page).area_shown(&rect(area));
            let area = Rect::new(
                f64::from(area.x0),
                f64::from(area.y0),
                f64::from(area.width()),
                f64::from(area.height()),
            );
            self.reveal(page, area);
        }
    }

    /// Paints the changed annotations onto the pictures that stand in for the pages in view.
    pub(super) fn paint_marks(&mut self, before: &Annotations, pages: &[u32]) {
        let Some(document) = &mut self.document else {
            return;
        };
        let edits = &document.edits;
        let after = edits.annotations();
        for &page in pages {
            let (Some(source), Some(slot)) = (
                edits.map().in_file(page),
                document.viewer.layout().page(page),
            ) else {
                continue;
            };
            if !slot.rect.intersects(&document.viewer.viewport()) {
                continue;
            }
            let (size, turn) = (slot.size, Turn::of(edits.pages(), slot));
            let turned = edits.pages().get(page as usize).map(|page| page.rotation);
            let turned = turned.unwrap_or_default().quarters();
            let all = strokes(source, turned, edits.in_file(source), before, after);
            if all.is_empty() {
                continue;
            }
            document.viewer.paint(page, |tile| {
                let grid = TileGrid::whole_page(size, tile.scale);
                let pixels = (grid.width_px, grid.height_px);
                let projection = Projection::new(turn, size, pixels);
                let area = [tile.x, tile.y, tile.width, tile.height];
                let touch = Touch::on(&all, &projection, area)?;
                let mut pixels = tile.pixels.clone();
                touch.paint(pixels.bytes_mut());
                Some(pixels)
            });
        }
    }

    /// Drops what is selected but not there any more.
    pub(super) fn prune_marks(&mut self) {
        let left = self.marks_of(&self.marking.chosen);
        let left: Vec<AnnotationId> = left.into_iter().map(|(_, mark)| mark.id).collect();
        if left.len() != self.marking.chosen.len() {
            self.marking.chosen = left;
        }
        // The mouse can rest on one that is still there, and then nobody tells where it is.
        let hovered = self.marking.hovered;
        self.marking.hovered = hovered.filter(|id| !self.marks_of(&[*id]).is_empty());
    }

    /// Notes which marking or note is under the mouse.
    pub(super) fn hover_mark(&mut self, at: (f32, f32)) {
        let place = self.page_point(at);
        self.marking.pointed = place;
        let hovered = place.and_then(|place| self.mark_at(place));
        if std::mem::replace(&mut self.marking.hovered, hovered) != hovered
            && let Some(ui) = self.ui.upgrade()
        {
            ui.set_has_mark(hovered.is_some());
            ui.set_has_note(hovered.is_some_and(|id| self.is_note(id)));
        }
    }

    pub(super) fn is_note(&self, id: AnnotationId) -> bool {
        let found = self.marks_of(&[id]);
        found.iter().any(|(_, mark)| mark.is_note())
    }

    /// Returns whether a click at a position of the view selects a marking or a note.
    pub(super) fn is_mark_at(&self, at: (f32, f32)) -> bool {
        let place = self.page_point(at);
        place.is_some_and(|place| self.mark_at(place).is_some())
    }

    /// Brings the window in line with the tool and the selected markings.
    pub(super) fn marks_changed(&mut self) {
        self.show_mark_tools();
        // What is under the mouse can be something else now.
        self.texts_changed();
        self.show();
        self.redraw();
    }

    pub(super) fn show_mark_tools(&self) {
        let Some(ui) = self.ui.upgrade() else { return };
        let chosen = self.marks_of(&self.marking.chosen);
        let chosen: Vec<Mark<'_>> = chosen.into_iter().map(|(_, mark)| mark).collect();
        let inks = self.settings.inks;
        ui.set_mark_tool(match self.marking.tool {
            None => MarkTool::None,
            Some(Tool::Mark(MarkupKind::Highlight)) => MarkTool::Highlight,
            Some(Tool::Mark(MarkupKind::StrikeOut)) => MarkTool::StrikeOut,
            Some(Tool::Mark(MarkupKind::Underline | MarkupKind::Squiggly)) => MarkTool::Underline,
            Some(Tool::Note) => MarkTool::Note,
        });
        let in_use = self.tool_in_use();
        let tool = chosen.first().map(Mark::tool).or(in_use);
        let tool = tool.unwrap_or(Tool::Mark(MarkupKind::Highlight));
        let swatches = Ink::ALL.map(|ink| Swatch {
            name: ink.name().into(),
            color: color(ink.rgb(tool)),
        });
        let swatches = ModelRc::from(Rc::new(VecModel::from(swatches.to_vec())));
        // A new list makes new buttons, and one of them can have the keyboard.
        if !ui.get_swatches().iter().eq(swatches.iter()) {
            ui.set_swatches(swatches);
        }
        let is_ink = |ink: Ink| match &chosen[..] {
            [] => in_use.is_some() && inks.get(tool) == ink,
            marks => {
                let mut marks = marks.iter();
                marks.all(|mark| mark.annotation.color() == ink.rgb(mark.tool()))
            }
        };
        let current = Ink::ALL.iter().position(|ink| is_ink(*ink));
        ui.set_current_swatch(current.map_or(-1, |current| current as i32));
        let of_tool = |tool| color(inks.get(tool).rgb(tool));
        ui.set_highlight_color(of_tool(Tool::Mark(MarkupKind::Highlight)));
        ui.set_underline_color(of_tool(Tool::Mark(MarkupKind::Underline)));
        ui.set_strike_out_color(of_tool(Tool::Mark(MarkupKind::StrikeOut)));
        ui.set_note_color(of_tool(Tool::Note));
        ui.set_selected_marks(chosen.len() as i32);
        let hovered = self.marking.hovered;
        ui.set_has_mark(hovered.is_some());
        ui.set_has_note(hovered.is_some_and(|id| self.is_note(id)));
        let status = match (&chosen[..], self.marking.tool) {
            _ if self.marking.writing.is_some() => "Writing. Press Esc when you are done".into(),
            ([], None) => String::new(),
            ([], Some(Tool::Mark(MarkupKind::Highlight))) => {
                "Drag over text to highlight it".into()
            }
            ([], Some(Tool::Mark(MarkupKind::StrikeOut))) => {
                "Drag over text to strike it out".into()
            }
            ([], Some(Tool::Mark(_))) => "Drag over text to underline it".into(),
            ([], Some(Tool::Note)) => "Click on the page to add a note, or press Enter".into(),
            (marks, _) => marks::describe(marks),
        };
        ui.set_mark_status(status.into());
        self.show_card(&ui);
    }

    /// Returns what the user has in hand, or writes on.
    fn tool_in_use(&self) -> Option<Tool> {
        let is_new = self.marking.writing.as_ref().is_some_and(Writing::is_new);
        self.marking.tool.or(is_new.then_some(Tool::Note))
    }

    /// Returns the frames around the selected markings on the `visible` pages, in whole device
    /// pixels of the document.
    pub(super) fn mark_frames(&self, visible: &Range<u32>) -> Vec<Rect> {
        let Some(document) = self.document.as_ref() else {
            return Vec::new();
        };
        let margin = FRAME * f64::from(self.view.scale);
        let marks = self.marks_of_pages(&self.marking.chosen, visible);
        let frames = marks.into_iter().filter_map(|(page, mark)| {
            let frame = on_screen(document, page, self.bounds_now(&mark)?)?;
            let frame = frame.inflate(margin, margin);
            let (left, top) = (frame.x.round(), frame.y.round());
            let (right, bottom) = (frame.right().round(), frame.bottom().round());
            Some(Rect::new(left, top, right - left, bottom - top))
        });
        frames.collect()
    }

    /// Shows these frames. Selected text and selected markings do not go together: whoever selects
    /// text lets go of the markings.
    pub(super) fn show_mark_frames(&mut self, visible: &Range<u32>) {
        let is_writing = self.marking.writing.is_some();
        if !is_writing && !self.marking.chosen.is_empty() && self.selector.span().is_some() {
            self.marking.chosen.clear();
            self.show_mark_tools();
        }
        let frames = self.mark_frames(visible).into_iter();
        let frames: Vec<Area> = frames
            .map(|frame| {
                Area::from(Rect {
                    x: frame.x - self.origin.x,
                    y: frame.y - self.origin.y,
                    ..frame
                })
            })
            .collect();
        rows::replace(&self.mark_frames, &frames);
    }
}

/// Returns what the user calls these, if they are one or of one kind.
fn word<'a, 'm: 'a>(marks: impl IntoIterator<Item = &'a Mark<'m>>) -> &'static str {
    let mut marks = marks.into_iter();
    if marks.all(Mark::is_note) {
        "note"
    } else {
        "marking"
    }
}

/// Returns where an area of the opened file is in the document of the window, in device pixels. It
/// is on this `page` of the window, and given as left, top, right and bottom side.
pub(super) fn on_screen(document: &Opened, page: u32, area: [f32; 4]) -> Option<Rect> {
    let slot = document.viewer.layout().page(page)?;
    let area = document.turn(page).area_shown(&rect(area));
    Some(Rect::new(
        slot.rect.x + f64::from(area.x0) * slot.scale_x,
        slot.rect.y + f64::from(area.y0) * slot.scale_y,
        f64::from(area.width()) * slot.scale_x,
        f64::from(area.height()) * slot.scale_y,
    ))
}

pub(super) fn rect([x0, y0, x1, y1]: [f32; 4]) -> blatt_text::Rect {
    blatt_text::Rect { x0, y0, x1, y1 }
}
