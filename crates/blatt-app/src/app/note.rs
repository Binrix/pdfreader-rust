//! Notes: putting them on a page, moving them, and a card beside them that shows what they say. What
//! people have written about a marking is read and written in the same way.
//!
//! The document does not change while somebody writes. Once they are done, all of it is one edit,
//! and a new note without any text has never been there.

use std::rc::Rc;

use blatt_doc::{AddAnnotations, AnnotationId, EditAnnotations, NewAnnotation};
use blatt_pdf::{Annotation, Edit, MAX_TEXT, Note, clean_text};
use blatt_view::{PagePoint, Point, Rect};
use slint::{Model, ModelRc, VecModel};

use super::App;
use super::mark::{color, on_screen, rect};
use crate::marks::{Mark, Tool};
use crate::selection::CLICK_DISTANCE;
use crate::{Area, MainWindow, Remark};

/// Distance in points by which an arrow key moves a note.
const NUDGE: f32 = 5.0;

/// What the user is writing.
pub struct Writing {
    subject: Subject,
    /// What is in the field so far.
    text: String,
}

/// What it is about.
#[derive(Clone, Copy)]
enum Subject {
    /// A note that is not in the document yet: the page of the opened file, and where its top-left
    /// corner is there.
    New { page: u32, place: [f32; 2] },
    /// A note or a marking that is there.
    There(AnnotationId),
}

impl Writing {
    /// Returns whether it is a note that is not in the document yet.
    pub fn is_new(&self) -> bool {
        matches!(self.subject, Subject::New { .. })
    }
}

/// A note under the mouse while its button is held.
pub struct NoteDrag {
    id: AnnotationId,
    /// The page of the window that it is on, and its area in the opened file.
    page: u32,
    area: [f32; 4],
    /// Where the button went down, in logical pixels of the view.
    start: (f32, f32),
    /// Where its top-left corner would be now, in the opened file. `None` as long as it can still
    /// be a click.
    place: Option<[f32; 2]>,
}

impl App {
    /// Takes a note in hand, or lays it aside.
    pub(super) fn take_note(&mut self) {
        if !self.is_editing() || !self.may_mark() {
            return;
        }
        self.selector.clear();
        let has_note = self.marking.tool() == Some(Tool::Note);
        self.take_tool((!has_note).then_some(Tool::Note));
    }

    /// Puts a new note with its middle at a place in the opened file, as far as the page goes, and
    /// has the user write on it.
    fn put_note(&mut self, at: PagePoint) {
        if !self.may_mark() {
            return;
        }
        let Some(document) = &self.document else {
            return;
        };
        let Some(page) = document.edits.map().in_file(at.page) else {
            return;
        };
        let Some(size) = document.file_sizes.get(page as usize) else {
            return;
        };
        let corner = |at: f64, size: f32| {
            let most = (size - Note::SIZE).max(0.0);
            (at as f32 - Note::SIZE / 2.0).clamp(0.0, most)
        };
        let place = [corner(at.x, size.width), corner(at.y, size.height)];
        self.selector.clear();
        // Whoever wants another one takes it in hand again. Otherwise, the click beside this one
        // that ends writing would put the next one there.
        self.take_tool(None);
        self.begin(Subject::New { page, place }, String::new());
    }

    /// Does what Enter means: puts the note in hand in the middle of the view, or has the user write
    /// on what is selected.
    pub(super) fn enter(&mut self) {
        if self.marking.tool() == Some(Tool::Note) {
            if let Some(at) = self.middle_of_view() {
                self.put_note(at);
            }
        } else if let [id] = self.marking.chosen[..] {
            self.write_on(id);
        }
    }

    /// Returns the place in the opened file in the middle of the view, or close to it on the
    /// current page.
    fn middle_of_view(&self) -> Option<PagePoint> {
        let document = self.document.as_ref()?;
        let (layout, view) = document.layout_and_viewport();
        let slot = layout.page(self.current_page())?;
        let seen = slot.rect.intersection(&view)?.center();
        let place = PagePoint {
            page: slot.index,
            x: (seen.x - slot.rect.x) / slot.scale_x,
            y: (seen.y - slot.rect.y) / slot.scale_y,
        };
        Some(document.turn(slot.index).place_in_file(place))
    }

    /// Puts a note where the context menu has opened.
    pub(super) fn add_note_there(&mut self) {
        if let Some(at) = self.marking.pointed.filter(|_| self.is_editing()) {
            self.put_note(at);
        }
    }

    /// Has the user write on what the context menu is about.
    pub(super) fn write_there(&mut self) {
        if let Some(id) = self.marking.hovered {
            self.selector.clear();
            self.choose_marks(vec![id]);
            self.write_on(id);
        }
    }

    /// Has the user change what a note says, or what is written about a marking.
    fn write_on(&mut self, id: AnnotationId) {
        if !self.is_editing() {
            return;
        }
        let marks = self.marks_of(&[id]);
        let Some((_, mark)) = marks.first() else {
            return;
        };
        let what = if mark.is_note() { "note" } else { "marking" };
        let reason = if mark.is_locked() {
            Some(format!("This {what} is locked and cannot be changed"))
        } else if mark.is_text_locked() {
            Some(format!("The text of this {what} cannot be changed"))
        } else {
            None
        };
        let text = mark.text().to_string();
        match reason {
            Some(reason) => self.notify(&reason),
            None if self.may_mark() => self.begin(Subject::There(id), text),
            None => {}
        }
    }

    fn begin(&mut self, subject: Subject, text: String) {
        if let Some(ui) = self.ui.upgrade() {
            ui.set_card_draft(text.as_str().into());
            ui.set_card_turn(ui.get_card_turn().wrapping_add(1));
        }
        self.marking.writing = Some(Writing { subject, text });
        self.marks_changed();
    }

    /// Takes in what the user has typed so far.
    pub fn typed(&mut self, text: &str) {
        let Some(writing) = &mut self.marking.writing else {
            return;
        };
        writing.text = text.into();
        if let Some((end, _)) = text.char_indices().nth(MAX_TEXT) {
            writing.text.truncate(end);
            if let Some(ui) = self.ui.upgrade() {
                ui.set_card_draft(writing.text.as_str().into());
            }
            self.notify(&format!("There is room for {MAX_TEXT} characters"));
        }
    }

    /// Ends writing on notes and in fields, and changes the document if there is anything new.
    pub fn finish_writing(&mut self) {
        self.finish_note();
        self.finish_field(false);
    }

    /// Ends writing on a note, and changes the document if there is anything new. Of a note without
    /// any text nothing is left.
    pub(super) fn finish_note(&mut self) {
        let Some(Writing { subject, text }) = self.marking.writing.take() else {
            return;
        };
        let text = clean_text(&text);
        let text = text.trim();
        match subject {
            Subject::New { .. } if text.is_empty() => {}
            Subject::New { page, place } => {
                let color = self.settings.inks.get(Tool::Note).rgb(Tool::Note);
                let annotation = Annotation::Note(Note::new(place, color, text));
                let edits = self.document.as_ref().map(|document| &document.edits);
                let number = edits.map_or(0, |edits| edits.annotations().next_number());
                let command = AddAnnotations::new([NewAnnotation { page, annotation }]);
                self.edit(|edits| edits.execute(Box::new(command)));
                self.marking.chosen = vec![AnnotationId::New(number)];
            }
            Subject::There(id) => {
                let marks = self.marks_of(&[id]);
                let Some((_, mark)) = marks.first() else {
                    return;
                };
                let (is_new, is_note) = (**mark.text() != *text, mark.is_note());
                if is_new && is_note && text.is_empty() {
                    self.delete_marks(vec![id]);
                } else if is_new {
                    let edits = [(id, Edit::rewritten(text))];
                    let command = EditAnnotations::new(edits);
                    self.edit(|edits| edits.execute(Box::new(command)));
                }
            }
        }
        self.prune_marks();
        self.marks_changed();
    }

    /// Closes the card, whose note or marking is no longer selected then.
    pub(super) fn close_card(&mut self) {
        self.finish_writing();
        self.leave_marks();
    }

    /// Takes in the mouse button going down at a position of the view, which is this place in the
    /// opened file. Returns `false` if that has nothing to do with notes.
    pub(super) fn press_note(
        &mut self,
        at: (f32, f32),
        place: PagePoint,
        is_repeated: bool,
    ) -> bool {
        if !self.is_editing() {
            return false;
        }
        match self.marking.tool() {
            Some(Tool::Note) => {
                self.put_note(place);
                return true;
            }
            Some(Tool::Mark(_)) => return false,
            None => {}
        }
        let id = self.mark_at(place).filter(|id| self.is_note(*id));
        let marks = self.marks_of(id.as_slice());
        let Some((page, mark)) = marks.first() else {
            return false;
        };
        let (id, page, Some(area)) = (mark.id, *page, mark.annotation.bounds()) else {
            return false;
        };
        if is_repeated {
            self.choose_marks(vec![id]);
            self.write_on(id);
            return true;
        }
        self.marking.dragged = Some(NoteDrag {
            id,
            page,
            area,
            start: at,
            place: None,
        });
        true
    }

    /// Moves the note under the mouse along with it. Returns `false` if there is none.
    pub(super) fn drag_note(&mut self, at: (f32, f32)) -> bool {
        let Some(drag) = &self.marking.dragged else {
            return false;
        };
        let moved = (at.0 - drag.start.0, at.1 - drag.start.1);
        if drag.place.is_none() && moved.0.hypot(moved.1) <= CLICK_DISTANCE {
            return true;
        }
        let pixels = |distance: f32| f64::from(distance * self.view.scale);
        let moved = Point::new(pixels(moved.0), pixels(moved.1));
        let slot = self.document.as_ref().and_then(|document| {
            let slot = document.viewer.layout().page(drag.page)?;
            Some((slot.scale_x, slot.scale_y))
        });
        let Some((scale_x, scale_y)) = slot else {
            return true;
        };
        let by = ((moved.x / scale_x) as f32, (moved.y / scale_y) as f32);
        let place = self.place_beside(drag.page, drag.area, by);
        let is_first = drag.place.is_none();
        if let Some(drag) = &mut self.marking.dragged {
            drag.place = place;
        }
        if is_first {
            self.show_mark_tools();
        }
        self.show();
        self.redraw();
        true
    }

    /// Returns the top-left corner in the opened file of a note with this `area` there, after it has
    /// gone to the right and down `by` so many points in the window. It stays on its page.
    fn place_beside(&self, page: u32, area: [f32; 4], by: (f32, f32)) -> Option<[f32; 2]> {
        let document = self.document.as_ref()?;
        let size = document.viewer.layout().page(page)?.size;
        let turn = document.turn(page);
        let shown = turn.area_shown(&rect(area));
        let (width, height) = (shown.width(), shown.height());
        let x = (shown.x0 + by.0).clamp(0.0, (size.width - width).max(0.0));
        let y = (shown.y0 + by.1).clamp(0.0, (size.height - height).max(0.0));
        let moved = turn.area_in_file(&rect([x, y, x + width, y + height]));
        Some([moved.x0, moved.y0])
    }

    /// Leaves the note that the mouse has moved where it is, or selects it if that was a click.
    /// Returns `false` if there is none.
    pub(super) fn release_note(&mut self) -> bool {
        let Some(NoteDrag { id, place, .. }) = self.marking.dragged.take() else {
            return false;
        };
        self.choose_marks(vec![id]);
        if let Some(place) = place {
            self.move_note(id, place);
        }
        self.marks_changed();
        true
    }

    /// Moves a note, unless it is locked. Returns whether it has moved.
    fn move_note(&mut self, id: AnnotationId, place: [f32; 2]) -> bool {
        let marks = self.marks_of(&[id]);
        if marks.iter().any(|(_, mark)| mark.is_locked()) {
            self.notify("This note is locked and cannot be moved");
            return false;
        }
        if !self.may_mark() {
            return false;
        }
        let command = EditAnnotations::new([(id, Edit::moved(place))]);
        let before = self.last_edit();
        // As long as nothing else has happened, moving with the keys is one edit.
        let goes_on = self.marking.nudged.is_some() && self.marking.nudged == before;
        self.edit(|edits| {
            let was_taken_back = goes_on && edits.take_back();
            edits.execute(Box::new(command)) || was_taken_back
        });
        self.last_edit() != before
    }

    /// Moves the selected note with an arrow key. Returns `false` if there is none.
    pub(super) fn nudge_note(&mut self, right: f32, down: f32) -> bool {
        let [id] = self.marking.chosen[..] else {
            return false;
        };
        if !self.is_editing() {
            return false;
        }
        let marks = self.marks_of(&[id]);
        let note = marks.first().filter(|(_, mark)| mark.is_note());
        let note = note.and_then(|(page, mark)| Some((*page, mark.annotation.bounds()?)));
        let Some((page, area)) = note else {
            return false;
        };
        let by = (right * NUDGE, down * NUDGE);
        if let Some(place) = self.place_beside(page, area, by)
            && place != [area[0], area[1]]
            && self.move_note(id, place)
        {
            self.marking.nudged = self.last_edit();
        }
        true
    }

    /// Returns where a marking or a note is now in the opened file, also while the mouse moves it.
    pub(super) fn bounds_now(&self, mark: &Mark<'_>) -> Option<[f32; 4]> {
        let [left, top, right, bottom] = mark.annotation.bounds()?;
        let dragged = self
            .marking
            .dragged
            .as_ref()
            .filter(|drag| drag.id == mark.id);
        let Some([x, y]) = dragged.and_then(|drag| drag.place) else {
            return Some([left, top, right, bottom]);
        };
        Some([x, y, x + right - left, y + bottom - top])
    }

    /// Returns the sign of a note that the window has to draw, because it is not on the page or not
    /// there: its page in the window, its area in the opened file, and its color.
    fn loose_note(&self) -> Option<(u32, [f32; 4], [u8; 3])> {
        if let Some(drag) = &self.marking.dragged {
            drag.place?;
            let marks = self.marks_of(&[drag.id]);
            let (page, mark) = marks.first()?;
            return Some((*page, self.bounds_now(mark)?, mark.annotation.color()));
        }
        let Subject::New { page, place } = self.marking.writing.as_ref()?.subject else {
            return None;
        };
        let shown = self.document.as_ref()?.edits.map().shown(page)?;
        let color = self.settings.inks.get(Tool::Note).rgb(Tool::Note);
        let [left, top] = place;
        let area = [left, top, left + Note::SIZE, top + Note::SIZE];
        Some((shown, area, color))
    }

    /// Shows what the card says, or hides it.
    pub(super) fn show_card(&self, ui: &MainWindow) {
        let marks = match self.marking.chosen[..] {
            [id] => self.marks_of(&[id]),
            _ => Vec::new(),
        };
        let mark = marks.first().map(|(_, mark)| mark);
        let is_writing = self.marking.writing.is_some();
        let is_new = self.marking.writing.as_ref().is_some_and(Writing::is_new);
        let mark = mark.filter(|mark| !is_new && (is_writing || mark.is_readable()));
        let is_moving = self
            .marking
            .dragged
            .as_ref()
            .is_some_and(|d| d.place.is_some());
        ui.set_shows_card(is_new || mark.is_some() && !is_moving);
        ui.set_card_writing(is_writing);
        if !is_new && mark.is_none() {
            return;
        }
        let ink = self.settings.inks.get(Tool::Note).rgb(Tool::Note);
        let tool = mark.map_or(Tool::Note, Mark::tool);
        ui.set_card_title(tool.name().into());
        ui.set_card_color(color(mark.map_or(ink, |mark| mark.annotation.color())));
        ui.set_card_author(mark.map_or("", Mark::author).into());
        ui.set_card_text(mark.map_or("", |mark| mark.text()).into());
        let may_write = mark.is_some_and(|mark| !mark.is_text_locked());
        ui.set_card_may_write(self.is_editing() && may_write);
        let answers = mark.into_iter().flat_map(Mark::answers);
        let answers: Vec<Remark> = answers
            .map(|answer| Remark {
                author: answer.author.as_ref().into(),
                text: answer.text.as_ref().into(),
            })
            .collect();
        // A new list makes new elements, and the user can have scrolled through them.
        if !ui.get_card_answers().iter().eq(answers.iter().cloned()) {
            ui.set_card_answers(ModelRc::from(Rc::new(VecModel::from(answers))));
        }
    }

    /// Puts the card and a sign that is not on the page yet where they belong.
    pub(super) fn show_note_places(&self, ui: &MainWindow) {
        let Some(document) = &self.document else {
            return;
        };
        let loose = self.loose_note();
        ui.set_shows_loose_note(loose.is_some());
        if let Some((page, area, rgb)) = loose
            && let Some(area) = on_screen(document, page, area)
        {
            ui.set_loose_note(Area::from(Rect {
                x: area.x - self.origin.x,
                y: area.y - self.origin.y,
                ..area
            }));
            ui.set_loose_note_color(color(rgb));
            ui.set_loose_note_line(color(Note::line_color(rgb)));
        }
        if !ui.get_shows_card() {
            return;
        }
        let marks = match self.marking.chosen[..] {
            [id] => self.marks_of(&[id]),
            _ => Vec::new(),
        };
        let chosen = || {
            let (page, mark) = marks.first()?;
            Some((*page, self.bounds_now(mark)?))
        };
        let subject = loose.map(|(page, area, _)| (page, area)).or_else(chosen);
        if let Some(area) = subject.and_then(|(page, area)| on_screen(document, page, area)) {
            let view = document.viewer.viewport();
            ui.set_card_subject(Area::from(Rect {
                x: area.x - view.x,
                y: area.y - view.y,
                ..area
            }));
        }
    }
}
