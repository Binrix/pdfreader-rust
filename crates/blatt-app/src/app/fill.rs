//! Filling in forms, which needs no tools: going to a field with mouse or keyboard, writing and
//! choosing in it, and leaving it again.
//!
//! The document does not change while somebody is busy with a field. Once they leave it, all of that
//! is one edit. Until then, the field is drawn alone, see [`field_pictures`](crate::field_pictures).

use std::ops::Range;
use std::rc::Rc;
use std::sync::Arc;

use blatt_doc::FillField;
use blatt_pdf::{Changes, Field, FieldId, FieldKind as Kind, FieldValue, Form, Layout};
use blatt_view::{PagePoint, Rect};
use slint::platform::Key;
use slint::{Model, ModelRc, SharedString, VecModel};

use super::App;
use super::mark::{on_screen, rect};
use crate::document::Opened;
use crate::edits::Refusal;
use crate::field_pictures::{FieldPainter, Picture, Target, Wanted};
use crate::fields::{self, Spot};
use crate::keys::Command;
use crate::{Area, FieldKind, FieldSpot, MainWindow, rows};

/// What the window remembers about the form.
#[derive(Default)]
pub struct Filling {
    /// The field that the user is busy with.
    active: Option<Active>,
    /// Where they want to go as soon as the document can be changed.
    wanted: Option<Way>,
    /// The field that they have left last, from where the Tab key goes on.
    last: Option<Spot>,
    /// Whether the Tab key has just left the form. Pressed once more, it goes on to the window.
    has_left: bool,
    /// The button of the form on which that of the mouse has gone down, and whether the mouse is
    /// still there.
    pressed: Option<(Spot, bool)>,
    painter: Option<FieldPainter>,
    /// The number of the last picture that somebody has asked for.
    asked: u64,
    /// The picture of a field that is about to be in the document, for the pages that have been
    /// drawn without it.
    leaving: Option<Picture>,
    /// The field that the keyboard has changed last, and the number of that edit. Together with the
    /// next ones it is one step.
    stepped: Option<(FieldId, u64)>,
    /// Whether the user has heard what forms cannot do here.
    has_told: bool,
    /// What the list of fields in the window is about.
    shown: Option<Shown>,
}

/// How somebody gets to a field.
#[derive(Debug, Clone, Copy)]
enum Way {
    /// With a click there.
    Click(Click),
    /// With the Tab key, forward or back.
    Step(bool),
}

/// A press of the mouse button in a field.
#[derive(Debug, Clone, Copy)]
pub struct Click {
    pub place: PagePoint,
    /// How many have followed each other.
    pub count: u32,
    pub shift: bool,
    pub ctrl: bool,
}

/// What decides where the fields are in the window, and what it says about them.
#[derive(PartialEq)]
struct Shown {
    pages: Range<u32>,
    /// Where the first of the pages is, and the zoom.
    place: Option<(Rect, f32)>,
    edit: u64,
    active: Option<Spot>,
    form: *const Form,
    is_allowed: bool,
}

/// A field that the user is busy with.
struct Active {
    spot: Spot,
    /// What the document has there.
    before: FieldValue,
    /// What the user has made of it. Of fields with text, it is what is written there.
    now: FieldValue,
    writing: Option<Writing>,
    /// The option that the keyboard is on.
    row: u32,
    /// Whether the options of a field are shown.
    is_open: bool,
    /// Whether the mouse button is held in the field.
    is_held: bool,
    /// What has been asked for last, and the picture that is there.
    target: Option<Target>,
    drawn: Option<u64>,
    picture: Option<Picture>,
}

/// Where the user is in the text of a field.
#[derive(Debug, Clone, Default)]
struct Writing {
    text: String,
    /// The ends of what is selected in bytes; the caret is at the second one.
    anchor: usize,
    cursor: usize,
    /// How far the text has been scrolled to the right and up, in points.
    moved: [f32; 2],
    /// Where the caret wants to be in lines that are long enough.
    goal: Option<f32>,
}

impl Active {
    /// Returns what the document would get now.
    fn value(&self, field: &Field) -> FieldValue {
        let Some(Writing { text, .. }) = &self.writing else {
            return self.now.clone();
        };
        if !matches!(field.kind, Kind::Combo { .. }) {
            return FieldValue::text(text.as_str());
        }
        let options = field.kind.options();
        let nth = options.iter().position(|option| *option.label == **text);
        match nth {
            Some(nth) => FieldValue::option(Some(nth as u32)),
            None if text.is_empty() => FieldValue::option(None),
            None => FieldValue::text(text.as_str()),
        }
    }

    fn is_changed(&self, field: &Field) -> bool {
        !self.value(field).is_same(&self.before)
    }
}

/// Returns the largest place in a text up to `at` where a character begins.
fn boundary(text: &str, at: usize) -> usize {
    (0..=at.min(text.len()))
        .rev()
        .find(|at| text.is_char_boundary(*at))
        .unwrap_or(0)
}

impl App {
    fn form(&self) -> Option<&Arc<Form>> {
        Some(self.document.as_ref()?.edits.form())
    }

    /// Returns the field at a place in the opened file, which is given with the page of the window.
    fn field_at(&self, place: PagePoint) -> Option<Spot> {
        let document = self.document.as_ref()?;
        let form = document.edits.form();
        let page = document.edits.map().in_file(place.page)?;
        let is_there = |(id, widget): &&(FieldId, u32)| {
            let field = form.field(*id);
            let widget = field.and_then(|field| field.widgets.get(*widget as usize));
            widget.is_some_and(|w| w.area.contains(place.x as f32, place.y as f32))
        };
        let found = form.on_page(page).iter().rev().find(is_there);
        found.map(|&(field, widget)| Spot { field, widget })
    }

    /// Returns what the mouse points at in the form.
    pub(super) fn open_field_at(&self, at: (f32, f32)) -> Option<bool> {
        let spot = self.field_at(self.page_point(at)?)?;
        let field = self.form()?.field(spot.field)?;
        let is_allowed = self.may_fill() != Some(false);
        (field.is_open() && is_allowed).then(|| field.kind.is_written())
    }

    /// Returns whether the document lets anybody fill in its form, or `None` before that is known.
    fn may_fill(&self) -> Option<bool> {
        let edits = &self.document.as_ref()?.edits;
        edits.is_ready().then(|| edits.allowed().fields)
    }

    /// Prepares for filling in the form, now that it is known.
    pub(super) fn form_arrived(&mut self) {
        let Some(document) = &mut self.document else {
            return;
        };
        let form = document.edits.form();
        if form.is_fillable() || form.undrawn().next().is_some() {
            // Whoever clicks on a field does not want to wait.
            let source = Arc::clone(&document.source);
            let outbox = self.outbox.clone();
            document.edits.prepare(source, document.generation, outbox);
        }
        self.show();
    }

    /// Goes on with the form, now that the document can be changed.
    pub(super) fn form_ready(&mut self) {
        let Some(document) = &self.document else {
            return;
        };
        let edits = &document.edits;
        if let Some(original) = edits.original().filter(|_| self.filling.painter.is_none())
            && edits.form().is_fillable()
        {
            let original = Arc::clone(original);
            let outbox = self.outbox.clone();
            self.filling.painter = Some(FieldPainter::new(original, document.generation, outbox));
        }
        // What is in the form is to be seen, also if no other program has drawn it.
        if edits.state().fields.is_empty() {
            let missing = edits.pages_of(edits.form().undrawn());
            if !missing.is_empty() {
                let before = edits.annotations().clone();
                self.show_marked(&before, missing);
            }
        }
        match self.filling.wanted.take() {
            Some(Way::Click(click)) => {
                self.press_on_field(click);
                self.release_field();
            }
            Some(Way::Step(is_forward)) => {
                self.step_field(is_forward);
            }
            None => {}
        }
        self.show();
    }

    /// Tells the user why the form stays as it is, if they have wanted to fill it in.
    pub(super) fn form_refused(&mut self, refusal: &Refusal) {
        if self.filling.wanted.take().is_some() {
            self.notify(&refusal.to_string());
        }
    }

    /// Returns whether there is a field at this place that can be filled in. With a tool in hand, the
    /// user means something else.
    pub(super) fn is_on_field(&self, place: PagePoint) -> bool {
        let spot = self
            .field_at(place)
            .filter(|_| self.marking.tool().is_none());
        let field = spot.and_then(|spot| self.form()?.field(spot.field));
        field.is_some_and(Field::is_open)
    }

    /// Takes in the mouse button going down on a field.
    pub(super) fn press_on_field(&mut self, click: Click) {
        self.filling.has_left = false;
        let Some(spot) = self.field_at(click.place) else {
            return;
        };
        match self.may_fill() {
            Some(true) => self.press_field(spot, click),
            Some(false) => {
                self.finish_field(false);
                self.notify("The author of this document does not allow filling in its form");
            }
            None => self.want_field(Way::Click(click)),
        }
    }

    /// Notes where the user wants to go, and has the document prepared for that.
    fn want_field(&mut self, way: Way) {
        self.filling.wanted = Some(way);
        if let Some(document) = &mut self.document {
            let source = Arc::clone(&document.source);
            let outbox = self.outbox.clone();
            document.edits.prepare(source, document.generation, outbox);
        }
    }

    /// Tells the user about a click on something that does nothing here.
    pub(super) fn click_dead_field(&mut self, place: PagePoint) {
        let Some(form) = self.form() else { return };
        if form.is_only_xfa() {
            if !std::mem::replace(&mut self.filling.has_told, true) {
                self.notify(
                    "This form only works in programs of Adobe, and cannot be filled in here",
                );
            }
            return;
        }
        let field = self.field_at(place).and_then(|spot| form.field(spot.field));
        match field.map(|field| (&field.kind, field.is_locked)) {
            Some((Kind::Signature, _)) => self.notify("Blatt cannot sign documents"),
            Some((Kind::PushButton, _)) => {
                self.notify("The buttons of this form do nothing in Blatt")
            }
            Some((_, true)) => self.notify("This field is locked and cannot be changed"),
            _ => {}
        }
    }

    /// Does what a press of the mouse button means in a field.
    fn press_field(&mut self, spot: Spot, click: Click) {
        let is_same = self.active_spot() == Some(spot);
        let Some(kind) = self.kind_of(spot) else {
            return;
        };
        if !is_same {
            self.go_to_field(spot);
        }
        match kind {
            Kind::CheckBox | Kind::Radio { .. } => self.filling.pressed = Some((spot, true)),
            Kind::List { .. } => self.press_row(click),
            _ => {
                let Some(active) = &mut self.filling.active else {
                    return;
                };
                active.is_open = matches!(kind, Kind::Combo { .. }) && !(is_same && active.is_open);
                active.is_held = true;
                self.place_caret(click, false);
            }
        }
        self.show();
    }

    fn kind_of(&self, spot: Spot) -> Option<Kind> {
        Some(self.form()?.field(spot.field)?.kind.clone())
    }

    fn active_spot(&self) -> Option<Spot> {
        self.filling.active.as_ref().map(|active| active.spot)
    }

    /// Returns whether they have made something else of it, which is not in the document yet.
    pub(super) fn has_field_draft(&self) -> bool {
        let Some(active) = &self.filling.active else {
            return false;
        };
        let field = self.form().and_then(|form| form.field(active.spot.field));
        field.is_some_and(|field| active.is_changed(field))
    }

    /// Goes to a field, and leaves the one before.
    fn go_to_field(&mut self, spot: Spot) {
        self.finish_writing();
        self.selector.clear();
        self.leave_marks();
        let Some(document) = &self.document else {
            return;
        };
        let form = document.edits.form();
        let (Some(field), Some(before)) =
            (form.field(spot.field), document.edits.value(spot.field))
        else {
            return;
        };
        let text = field
            .kind
            .is_written()
            .then(|| field.shown(before).to_string());
        let writing = text.map(|text| Writing {
            anchor: 0,
            cursor: text.len(),
            text,
            ..Writing::default()
        });
        let row = match before {
            FieldValue::Options { chosen, .. } => chosen.first().copied(),
            _ => None,
        };
        let value = before.clone();
        let (before, now) = (value.clone(), value.clone());
        self.filling.active = Some(Active {
            spot,
            before,
            now,
            writing,
            row: row.unwrap_or(0),
            is_open: false,
            is_held: false,
            target: None,
            drawn: None,
            picture: None,
        });
        self.filling.last = Some(spot);
        self.hand_over_text();
        self.field_changed();
        self.tell_boxes(spot, &value);
    }

    /// Gives the input of the window the text, with the caret where it belongs, and the keyboard.
    fn hand_over_text(&mut self) {
        let Some(ui) = self.ui.upgrade() else { return };
        let writing = self
            .filling
            .active
            .as_ref()
            .and_then(|a| a.writing.as_ref());
        let writing = writing.cloned().unwrap_or_default();
        ui.set_field_draft(writing.text.as_str().into());
        ui.set_field_anchor(writing.anchor as i32);
        ui.set_field_cursor(writing.cursor as i32);
        ui.set_field_turn(ui.get_field_turn().wrapping_add(1));
    }

    /// Returns where the letters of the field are, which the user is writing in.
    fn field_layout(&self) -> Option<Layout> {
        let active = self.filling.active.as_ref()?;
        let text = &active.writing.as_ref()?.text;
        let Spot { field, widget } = active.spot;
        self.form()?.layout(field, widget as usize, text)
    }

    /// Returns where a place on the page is in the box of the active field.
    fn in_field(&self, place: PagePoint) -> Option<[f32; 2]> {
        let Spot { field, widget } = self.active_spot()?;
        let widget = self.form()?.field(field)?.widgets.get(widget as usize)?;
        Some(widget.style.in_box([place.x as f32, place.y as f32]))
    }

    /// Puts the caret where the mouse is. Two clicks select a word, and three everything; with Shift
    /// or while the button `is_held`, the selection grows to there.
    fn place_caret(&mut self, click: Click, is_held: bool) {
        let (Some(layout), Some([x, y])) = (self.field_layout(), self.in_field(click.place)) else {
            return;
        };
        let Some(writing) = self
            .filling
            .active
            .as_mut()
            .and_then(|a| a.writing.as_mut())
        else {
            return;
        };
        let [right, up] = writing.moved;
        let at = layout.offset_at(x - right, y - up);
        (writing.anchor, writing.cursor) = match click.count {
            _ if is_held || click.shift => (writing.anchor, at),
            0 | 1 => (at, at),
            2 => fields::word_at(&writing.text, at),
            _ => (0, writing.text.len()),
        };
        writing.goal = None;
        self.hand_over_text();
        self.caret_moved();
    }

    /// Moves along with the mouse, whose button is held in a field. Returns `false` if it is not.
    pub(super) fn drag_in_field(&mut self, at: (f32, f32)) -> bool {
        if let Some((spot, _)) = self.filling.pressed {
            let place = self.page_point(at);
            let is_there = place.and_then(|place| self.field_at(place)) == Some(spot);
            self.filling.pressed = Some((spot, is_there));
            return true;
        }
        if !self
            .filling
            .active
            .as_ref()
            .is_some_and(|active| active.is_held)
        {
            return false;
        }
        if let Some(place) = self.page_point(at) {
            let click = Click {
                place,
                count: 1,
                shift: true,
                ctrl: false,
            };
            let has_rows = self.active_rows().is_some();
            match has_rows {
                true => self.press_row(click),
                false => self.place_caret(click, true),
            }
        }
        true
    }

    /// Takes in the mouse button going up. Returns `false` if it has not gone down in the form.
    pub(super) fn release_field(&mut self) -> bool {
        let was_held = self.filling.active.as_mut().is_some_and(|active| {
            let was_held = active.is_held;
            active.is_held = false;
            was_held
        });
        let Some((spot, is_there)) = self.filling.pressed.take() else {
            return was_held;
        };
        if is_there {
            self.switch(spot, false);
        }
        true
    }

    /// Switches a button of the form on or off. If that has been done with the arrow keys, it is one
    /// step together with the last one.
    fn switch(&mut self, spot: Spot, is_step: bool) {
        let Some(document) = &self.document else {
            return;
        };
        let field = document.edits.form().field(spot.field);
        let (Some(field), Some(value)) = (field, document.edits.value(spot.field)) else {
            return;
        };
        let new = match is_step {
            true => field.switched_on(spot.widget as usize),
            false => field.clicked(spot.widget as usize, value),
        };
        self.fill(spot, new, is_step);
        self.begin_again(spot);
    }

    /// Goes back to a field after it has changed.
    fn begin_again(&mut self, spot: Spot) {
        self.go_to_field(spot);
        self.show();
    }

    /// Changes the document, unless it has this value already.
    fn fill(&mut self, spot: Spot, value: FieldValue, is_step: bool) {
        let Some(document) = &self.document else {
            return;
        };
        let edits = &document.edits;
        let Some(field) = edits.form().field(spot.field) else {
            return;
        };
        let page = field
            .widgets
            .get(spot.widget as usize)
            .map_or(0, |w| w.page);
        let goes_on = is_step && self.filling.stepped == Some((spot.field, edits.number()));
        let is_known = edits
            .value(spot.field)
            .is_some_and(|old| old.is_same(&value));
        if is_known {
            return;
        }
        // Everything that people can do in a field ends in something that it can have. If not, that
        // would take all later changes along once it fails.
        if !edits.form().accepts(spot.field, &value) {
            debug_assert!(false, "a value that does not fit its field");
            return self.notify("This cannot be written into the field");
        }
        if !self.tell_boxes(spot, &value) {
            self.tell_limits(spot);
        }
        let command = FillField::new(spot.field, page, value.clone());
        let mut is_new = false;
        self.edit(|edits| {
            let was_taken_back = goes_on && edits.take_back();
            let old = edits.value(spot.field);
            // The keys can have come back to where they have begun.
            is_new = old.is_none_or(|old| !old.is_same(&value));
            is_new && edits.execute(Box::new(command)) || was_taken_back
        });
        let number = self.last_edit().unwrap_or(0);
        self.filling.stepped = (is_step && is_new).then_some((spot.field, number));
    }

    /// Tells the user which characters of a field cannot be shown, if there are any. They are still in
    /// its value, and nobody would know what the boxes mean.
    fn tell_boxes(&mut self, spot: Spot, value: &FieldValue) -> bool {
        let form = self.form();
        let Some((form, field)) = form.and_then(|form| Some((form, form.field(spot.field)?)))
        else {
            return false;
        };
        let shown = match &field.kind {
            Kind::Text {
                is_password: true, ..
            } => return false,
            // All of its options are to be seen.
            Kind::List { options, .. } => options.iter().map(|option| &*option.label).collect(),
            _ => field.shown(value).to_string(),
        };
        let missing = form.unwritable(spot.field, &shown);
        let has_any = !missing.is_empty();
        if has_any {
            self.notify(&fields::Left::Boxes(missing).to_string());
        }
        has_any
    }

    /// Tells the user once what other programs would do with this form.
    fn tell_limits(&mut self, spot: Spot) {
        let Some(form) = self.form() else { return };
        let is_password = matches!(
            form.field(spot.field).map(|field| &field.kind),
            Some(Kind::Text {
                is_password: true,
                ..
            })
        );
        let has_scripts = form.calculates || form.has_xfa;
        if is_password {
            self.notify("Passwords are not saved with the document");
        } else if has_scripts && !std::mem::replace(&mut self.filling.has_told, true) {
            self.notify("Blatt does not run the scripts of this form, so check its sums yourself");
        }
    }

    /// Ends with the field that the user is busy with: what they have done there becomes an edit. If
    /// it `stays`, they can go on.
    pub(super) fn finish_field(&mut self, stays: bool) {
        self.filling.pressed = None;
        let Some(mut active) = self.filling.active.take() else {
            return;
        };
        let field = self.form().and_then(|form| form.field(active.spot.field));
        if let Some(field) = field {
            let value = active.value(field);
            self.filling.leaving = active.picture.clone();
            self.fill(active.spot, value.clone(), false);
            self.filling.leaving = None;
            active.before = value;
        }
        if stays {
            self.filling.active = Some(active);
        }
        self.show_edits();
        self.show();
        self.redraw();
    }

    /// Leaves the field as the document has it. Returns `false` if there is none.
    pub(super) fn discard_field(&mut self) -> bool {
        self.filling.pressed = None;
        let had_any = self.filling.active.take().is_some();
        if had_any {
            self.show_edits();
            self.show();
            self.redraw();
        }
        had_any
    }

    /// Forgets everything about the form, because another document comes.
    pub(super) fn forget_form(&mut self) {
        self.filling = Filling::default();
    }

    /// Paints the field that has just been filled in onto the pictures that stand in for its page.
    pub(super) fn paint_field(&mut self) {
        let (Some(picture), Some(document)) = (&self.filling.leaving, &mut self.document) else {
            return;
        };
        let Target { page, scale, .. } = picture.target;
        document.viewer.paint(page, |tile| {
            let area = [tile.x, tile.y, tile.width, tile.height];
            if tile.scale != scale || !picture.touches(area) {
                return None;
            }
            let mut pixels = tile.pixels.clone();
            picture.paint(area, blatt_view::PixelBuffer::bytes_mut(&mut pixels));
            Some(pixels)
        });
    }

    /// Goes to the next field, or to the previous one, and brings it into view. Returns `false` if
    /// there is none; then the key goes on through the window.
    pub(super) fn step_field(&mut self, is_forward: bool) -> bool {
        let Some(document) = &self.document else {
            return false;
        };
        let form = Arc::clone(document.edits.form());
        if !form.is_fillable() {
            if form.is_only_xfa() && !std::mem::replace(&mut self.filling.has_told, true) {
                self.notify(
                    "This form only works in programs of Adobe, and cannot be filled in here",
                );
            }
            return false;
        }
        match self.may_fill() {
            Some(true) => {}
            Some(false) => return false,
            None => {
                self.want_field(Way::Step(is_forward));
                return true;
            }
        }
        let was_active = self.active_spot();
        if was_active.is_none() && std::mem::take(&mut self.filling.has_left) {
            return false;
        }
        self.finish_field(false);
        let Some(next) = self.field_beside(&form, was_active, is_forward) else {
            self.filling.has_left = was_active.is_some();
            return false;
        };
        self.go_to_field(next);
        self.reveal_field(next);
        true
    }

    /// Returns the field after this one, or before it. Without one, it is the first one in view, or
    /// the one after that the user has left last.
    fn field_beside(&self, form: &Form, from: Option<Spot>, is_forward: bool) -> Option<Spot> {
        let document = self.document.as_ref()?;
        let edits = &document.edits;
        let count = edits.map().len() as u32;
        let on_page = |page: u32| -> Vec<Spot> {
            let source = edits.map().in_file(page);
            let value = |id| edits.value(id).cloned();
            source.map_or(Vec::new(), |source| fields::stops(form, source, value))
        };
        let page_of = |spot: Spot| {
            let widget = form.field(spot.field)?.widgets.get(spot.widget as usize)?;
            edits.map().shown(widget.page)
        };
        let is_in_view = |spot: &Spot| self.is_field_in_view(*spot);
        let from = from.or(self.filling.last.filter(is_in_view));
        let start = from.and_then(page_of);
        let pages: Vec<u32> = match (is_forward, start.unwrap_or(self.current_page())) {
            (true, start) => (start..count).collect(),
            (false, start) => (0..count.min(start + 1)).rev().collect(),
        };
        for page in pages {
            let mut stops = on_page(page);
            if !is_forward {
                stops.reverse();
            }
            let Some(from) = from.filter(|_| start == Some(page)) else {
                // Somebody who has scrolled there does not want to go back to the top of the page.
                let in_view = stops
                    .iter()
                    .find(|spot| start.is_none() && is_in_view(spot));
                if let Some(first) = in_view.or(stops.first()) {
                    return Some(*first);
                }
                continue;
            };
            // Of a group of buttons, another one can be the stop now.
            let at = stops
                .iter()
                .position(|stop| stop.field == from.field && *stop == from);
            let at = at.or_else(|| stops.iter().position(|stop| stop.field == from.field));
            if let Some(next) = stops.get(at.map_or(0, |at| at + 1)) {
                return Some(*next);
            }
        }
        None
    }

    /// Returns where a field is in the document of the window, in device pixels.
    fn field_on_screen(&self, spot: Spot) -> Option<(u32, Rect)> {
        let document = self.document.as_ref()?;
        let field = document.edits.form().field(spot.field)?;
        let widget = field.widgets.get(spot.widget as usize)?;
        let page = document.edits.map().shown(widget.page)?;
        Some((page, on_screen(document, page, widget.area.bounds())?))
    }

    fn is_field_in_view(&self, spot: Spot) -> bool {
        let view = self.document.as_ref().map(|d| d.viewer.viewport());
        let area = self.field_on_screen(spot);
        view.zip(area)
            .is_some_and(|(view, (_, area))| area.intersects(&view))
    }

    fn reveal_field(&mut self, spot: Spot) {
        self.reveal_on_screen(self.field_on_screen(spot));
        self.show();
    }

    /// Scrolls to where the user writes, if they have left it out of view. A field that is larger than
    /// the view follows the caret.
    fn follow_caret(&mut self) {
        let (Some(document), Some(active)) = (&self.document, &self.filling.active) else {
            return;
        };
        let view = document.viewer.viewport();
        let fits = |area: &Rect| area.width <= view.width && area.height <= view.height;
        let field = self.field_on_screen(active.spot);
        let place = match field.filter(|(_, area)| fits(area)) {
            Some(field) => Some(field),
            None => self.caret_on_screen(document, active),
        };
        let is_whole = |area: Rect| {
            (area.x >= view.x && area.right() <= view.right())
                && (area.y >= view.y && area.bottom() <= view.bottom())
        };
        self.reveal_on_screen(place.filter(|(_, area)| !is_whole(*area)));
    }

    /// Scrolls to an area of a page that is where the layout has it.
    fn reveal_on_screen(&mut self, place: Option<(u32, Rect)>) {
        let place = self.document.as_ref().and_then(|document| {
            let (page, area) = place?;
            let slot = document.viewer.layout().page(page)?;
            Some((
                page,
                Rect::new(
                    (area.x - slot.rect.x) / slot.scale_x,
                    (area.y - slot.rect.y) / slot.scale_y,
                    area.width / slot.scale_x,
                    area.height / slot.scale_y,
                ),
            ))
        });
        if let Some((page, area)) = place {
            self.reveal(page, area);
        }
    }

    /// Takes in what the input of the window has made of the text.
    pub fn field_typed(&mut self, text: &str, cursor: usize) {
        let (Some(form), Some(active)) = (
            self.document.as_ref().map(|d| Arc::clone(d.edits.form())),
            &mut self.filling.active,
        ) else {
            return;
        };
        let Some(writing) = &mut active.writing else {
            return;
        };
        let typed = fields::typed(&form, active.spot, &writing.text, text, cursor);
        let differs = typed.text != text;
        writing.text = typed.text;
        (writing.anchor, writing.cursor) = (typed.cursor, typed.cursor);
        writing.goal = None;
        if differs {
            self.hand_over_text();
        }
        if let Some(left) = typed.left {
            self.notify(&left.to_string());
        }
        self.caret_moved();
        self.field_changed();
        self.follow_caret();
    }

    /// Notes where the input of the window has its caret, and the other end of what is selected.
    pub fn field_moved(&mut self, anchor: usize, cursor: usize) {
        let Some(writing) = self
            .filling
            .active
            .as_mut()
            .and_then(|a| a.writing.as_mut())
        else {
            return;
        };
        let place = |at| boundary(&writing.text, at);
        let new = (place(anchor), place(cursor));
        if (writing.anchor, writing.cursor) != new {
            (writing.anchor, writing.cursor) = new;
            writing.goal = None;
            self.caret_moved();
            self.follow_caret();
        }
    }

    /// Scrolls the text in its field so that the caret can be seen.
    fn caret_moved(&mut self) {
        let layout = self.field_layout();
        let writing = self
            .filling
            .active
            .as_mut()
            .and_then(|a| a.writing.as_mut());
        if let (Some(layout), Some(writing)) = (layout, writing) {
            let moved = layout.scrolled(writing.cursor, writing.moved);
            if std::mem::replace(&mut writing.moved, moved) != moved {
                self.field_changed();
            }
        }
        self.show();
        self.redraw();
    }

    /// Has the field drawn as it is now.
    fn field_changed(&mut self) {
        if let Some(active) = &mut self.filling.active {
            active.target = None;
        }
        self.show_edits();
        self.show();
        self.redraw();
    }

    /// Takes in a key that has been pressed in a field. Returns `false` if it means nothing there, and
    /// then the input of the window gets it.
    pub fn field_key(&mut self, text: &str, ctrl: bool, shift: bool, alt: bool) -> bool {
        let mut chars = text.chars();
        let (Some(key), None) = (chars.next(), chars.next()) else {
            return false;
        };
        let Some(spot) = self.active_spot() else {
            return false;
        };
        let is = |k: Key| key == char::from(k);
        let is_back = is(Key::Backtab) || is(Key::Tab) && shift;
        if (is_back || is(Key::Tab)) && !ctrl && !alt {
            return self.step_field(!is_back);
        }
        let is_open = self
            .filling
            .active
            .as_ref()
            .is_some_and(|active| active.is_open);
        if is(Key::Escape) {
            if is_open {
                self.open_choices(false);
            } else {
                self.discard_field();
            }
            return true;
        }
        if ctrl && self.undo_in_field(key, shift) {
            return true;
        }
        let Some(kind) = self.kind_of(spot) else {
            return false;
        };
        // The input of the window would take these for itself, and nothing would happen.
        let is_writing = self.filling.active.as_ref();
        let is_writing = is_writing.is_some_and(|active| active.writing.is_some());
        let screen = match is(Key::PageUp) {
            true => Some(Command::ScreenUp),
            false => is(Key::PageDown).then_some(Command::ScreenDown),
        };
        if let Some(command) = screen.filter(|_| is_writing && !is_open) {
            self.run(command);
            return true;
        }
        let is_taken = match kind {
            Kind::Text { is_multiline, .. } => self.key_in_text(key, is_multiline, ctrl, shift),
            Kind::CheckBox => {
                if key == ' ' && !ctrl {
                    self.switch(spot, false);
                }
                key == ' ' && !ctrl
            }
            Kind::Radio { .. } => self.key_in_group(key, spot, ctrl),
            Kind::Combo { is_editable, .. } => self.key_in_combo(key, is_editable, ctrl, alt),
            Kind::List { is_multiple, .. } => self.key_in_list(key, is_multiple, ctrl, shift),
            _ => false,
        };
        if is_taken {
            self.follow_caret();
        }
        is_taken
    }

    /// Undoes what has been done before the user has come to this field, if they have done nothing in
    /// it. Otherwise it is the text that changes, which is up to the input.
    fn undo_in_field(&mut self, key: char, shift: bool) -> bool {
        let command = match key.to_ascii_lowercase() {
            'z' if shift => Command::Redo,
            'z' => Command::Undo,
            'y' => Command::Redo,
            _ => return false,
        };
        let edits = self.document.as_ref().map(|document| &document.edits);
        let has_any = edits.is_some_and(|edits| match command {
            Command::Undo => edits.can_undo(),
            _ => edits.can_redo(),
        });
        if self.has_field_draft() || !has_any {
            return false;
        }
        self.discard_field();
        self.run(command);
        true
    }

    fn key_in_text(&mut self, key: char, is_multiline: bool, ctrl: bool, shift: bool) -> bool {
        let is = |k: Key| key == char::from(k);
        if is(Key::Return) && (ctrl || !is_multiline) {
            self.finish_field(false);
            return true;
        }
        let (up, down) = (is(Key::UpArrow), is(Key::DownArrow));
        let (home, end) = (is(Key::Home), is(Key::End));
        if ctrl || !(up || down || home || end) {
            return false;
        }
        if !is_multiline {
            // There is nothing above or below.
            return up || down;
        }
        let layout = self.field_layout();
        let writing = self
            .filling
            .active
            .as_mut()
            .and_then(|a| a.writing.as_mut());
        let (Some(layout), Some(writing)) = (layout, writing) else {
            return true;
        };
        let goal = writing.goal.unwrap_or(layout.caret(writing.cursor)[0]);
        let to = if up || down {
            fields::line_beside(&layout, &writing.text, writing.cursor, down, goal)
        } else {
            layout.ends(writing.cursor)[usize::from(end)]
        };
        writing.cursor = to;
        if !shift {
            writing.anchor = to;
        }
        self.hand_over_text();
        self.caret_moved();
        if let Some(writing) = self
            .filling
            .active
            .as_mut()
            .and_then(|a| a.writing.as_mut())
        {
            writing.goal = (up || down).then_some(goal);
        }
        true
    }

    /// Goes through the buttons of a group, of which one is switched on.
    fn key_in_group(&mut self, key: char, spot: Spot, ctrl: bool) -> bool {
        let is = |k: Key| key == char::from(k);
        let step = match () {
            () if ctrl => return false,
            () if key == ' ' => {
                self.switch(spot, false);
                return true;
            }
            () if is(Key::UpArrow) || is(Key::LeftArrow) => -1,
            () if is(Key::DownArrow) || is(Key::RightArrow) => 1,
            () => return false,
        };
        let field = self.form().and_then(|form| form.field(spot.field));
        let widgets = field.map_or(&[][..], |field| &field.widgets);
        let count = widgets.len() as i64;
        let others = (1..count).map(|nth| (i64::from(spot.widget) + step * nth).rem_euclid(count));
        let next = others.map(|nth| nth as u32).find(|nth| {
            let widget = &widgets[*nth as usize];
            let edits = self.document.as_ref().map(|document| &document.edits);
            widget.is_shown && edits.is_some_and(|e| e.map().shown(widget.page).is_some())
        });
        if let Some(widget) = next {
            let spot = Spot { widget, ..spot };
            self.switch(spot, true);
            self.reveal_field(spot);
        }
        true
    }

    fn key_in_combo(&mut self, key: char, is_editable: bool, ctrl: bool, alt: bool) -> bool {
        let is = |k: Key| key == char::from(k);
        let is_open = self
            .filling
            .active
            .as_ref()
            .is_some_and(|active| active.is_open);
        let (up, down) = (is(Key::UpArrow), is(Key::DownArrow));
        if alt && (up || down) || key == ' ' && !is_editable && !ctrl {
            self.open_choices(!is_open);
            return true;
        }
        if is(Key::Return) {
            match is_open {
                true => self.open_choices(false),
                false => self.finish_field(false),
            }
            return true;
        }
        if ctrl || alt {
            return false;
        }
        let Some((count, current)) = self.choice_now() else {
            return false;
        };
        let last = count.saturating_sub(1);
        let next = match () {
            () if count == 0 => return up || down,
            () if up => current.map_or(0, |nth| nth.saturating_sub(1)),
            () if down => current.map_or(0, |nth| (nth + 1).min(last)),
            () if is_editable => return false,
            () if is(Key::Home) => 0,
            () if is(Key::End) => last,
            () if is(Key::Delete) || is(Key::Backspace) => {
                self.choose_option(None);
                return true;
            }
            () => match self.option_with(current, key) {
                Some(nth) => nth,
                None => return false,
            },
        };
        self.choose_option(Some(next));
        true
    }

    /// Returns how many options the active field has, and which one is chosen.
    fn choice_now(&self) -> Option<(u32, Option<u32>)> {
        let active = self.filling.active.as_ref()?;
        let field = self.form()?.field(active.spot.field)?;
        let chosen = match active.value(field) {
            FieldValue::Options { chosen, .. } => chosen.first().copied(),
            _ => None,
        };
        Some((field.kind.options().len() as u32, chosen))
    }

    fn option_with(&self, current: Option<u32>, key: char) -> Option<u32> {
        let active = self.filling.active.as_ref()?;
        let options = self.form()?.field(active.spot.field)?.kind.options();
        let labels: Vec<&str> = options.iter().map(|option| &*option.label).collect();
        let is_letter = key.is_alphanumeric();
        is_letter
            .then(|| fields::option_with(&labels, current, key))
            .flatten()
    }

    /// Chooses an option of a field that shows one of them.
    fn choose_option(&mut self, nth: Option<u32>) {
        let Some(form) = self.document.as_ref().map(|d| Arc::clone(d.edits.form())) else {
            return;
        };
        let Some(active) = &mut self.filling.active else {
            return;
        };
        active.now = FieldValue::option(nth);
        let label = form
            .field(active.spot.field)
            .map(|field| field.shown(&active.now));
        if let Some(writing) = &mut active.writing {
            *writing = Writing {
                text: label.map_or_else(String::new, |label| label.to_string()),
                ..Writing::default()
            };
            writing.cursor = writing.text.len();
            self.hand_over_text();
        }
        self.field_changed();
    }

    /// Takes in a click on one of the options that the window shows.
    pub fn choose(&mut self, nth: usize) {
        self.choose_option(Some(nth as u32));
        self.open_choices(false);
        self.finish_field(true);
        // The click has taken the keyboard away.
        self.hand_over_text();
    }

    fn open_choices(&mut self, is_open: bool) {
        if let Some(active) = &mut self.filling.active {
            active.is_open = is_open;
        }
        self.show();
        self.redraw();
    }

    fn active_rows(&self) -> Option<blatt_pdf::Rows> {
        let Spot { field, widget } = self.active_spot()?;
        self.form()?.rows_of(field, widget as usize)
    }

    /// Selects the option of a list under the mouse. With Shift, all up to there are, and with Ctrl
    /// it is switched on or off alone, if the list lets people select several.
    fn press_row(&mut self, click: Click) {
        let (Some(rows), Some([_, y])) = (self.active_rows(), self.in_field(click.place)) else {
            return;
        };
        let Some(active) = &mut self.filling.active else {
            return;
        };
        active.is_held = true;
        let top = match active.now {
            FieldValue::Options { top, .. } => top,
            _ => 0,
        };
        if let Some(nth) = rows.at(y, top) {
            self.select_row(nth, click.ctrl, click.shift);
        }
    }

    fn select_row(&mut self, nth: u32, is_toggled: bool, is_extended: bool) {
        let rows = self.active_rows();
        let is_multiple = self
            .active_spot()
            .and_then(|spot| self.kind_of(spot))
            .is_some_and(|kind| {
                matches!(
                    kind,
                    Kind::List {
                        is_multiple: true,
                        ..
                    }
                )
            });
        let Some(active) = &mut self.filling.active else {
            return;
        };
        let FieldValue::Options { chosen, top } = &active.now else {
            return;
        };
        let mut new: Vec<u32> = match () {
            () if is_multiple && is_toggled => {
                let mut new = chosen.to_vec();
                match new.iter().position(|other| *other == nth) {
                    Some(place) => {
                        new.remove(place);
                    }
                    None => new.push(nth),
                }
                new
            }
            () if is_multiple && is_extended => {
                (active.row.min(nth)..=active.row.max(nth)).collect()
            }
            () => vec![nth],
        };
        new.sort_unstable();
        if !(is_extended && is_multiple) {
            active.row = nth;
        }
        let top = rows.map_or(*top, |rows| rows.scrolled(nth, *top));
        let now = FieldValue::Options {
            chosen: new.into(),
            top,
        };
        if active.now != now {
            active.now = now;
            self.field_changed();
        }
    }

    fn key_in_list(&mut self, key: char, is_multiple: bool, ctrl: bool, shift: bool) -> bool {
        let is = |k: Key| key == char::from(k);
        let (Some((count, _)), Some(rows)) = (self.choice_now(), self.active_rows()) else {
            return false;
        };
        let Some(active) = &mut self.filling.active else {
            return false;
        };
        let (row, last) = (active.row, count.saturating_sub(1));
        // The first press in an empty list selects where it begins.
        let is_empty =
            matches!(&active.now, FieldValue::Options { chosen, .. } if chosen.is_empty());
        if is(Key::Return) {
            self.finish_field(false);
            return true;
        }
        if ctrl && is_multiple && key.eq_ignore_ascii_case(&'a') {
            if let FieldValue::Options { chosen, .. } = &mut active.now {
                *chosen = (0..count).collect();
            }
            self.field_changed();
            return true;
        }
        if is(Key::Delete) || is(Key::Backspace) {
            if let FieldValue::Options { chosen, .. } = &mut active.now {
                *chosen = Arc::default();
            }
            self.field_changed();
            return true;
        }
        let next = match () {
            () if count == 0 => return false,
            () if is(Key::UpArrow) => row.saturating_sub(1),
            () if is(Key::DownArrow) => (row + 1).min(last),
            () if is(Key::Home) => 0,
            () if is(Key::End) => last,
            () if is(Key::PageUp) => row.saturating_sub(rows.whole()),
            () if is(Key::PageDown) => (row + rows.whole()).min(last),
            () if key == ' ' => {
                self.select_row(row, is_multiple, false);
                return true;
            }
            () if ctrl => return false,
            () => match self.option_with(Some(row), key) {
                Some(nth) => nth,
                None => return false,
            },
        };
        let next = if is_empty && row == 0 && is(Key::DownArrow) {
            0
        } else {
            next
        };
        self.select_row(next, false, shift);
        true
    }

    /// Scrolls the list under the mouse that the user is busy with. Returns `false` if there is none.
    pub(super) fn scroll_options(&mut self, at: (f32, f32), up: f32) -> bool {
        let place = self.page_point(at);
        let spot = place.and_then(|place| self.field_at(place));
        if spot.is_none() || spot != self.active_spot() {
            return false;
        }
        let Some(rows) = self.active_rows() else {
            return false;
        };
        let Some(active) = &mut self.filling.active else {
            return false;
        };
        if let FieldValue::Options { top, .. } = &mut active.now {
            let new = match up > 0.0 {
                true => top.saturating_sub(1),
                false => (*top + 1).min(rows.last_top()),
            };
            if std::mem::replace(top, new) != new {
                self.field_changed();
            }
        }
        true
    }

    /// Goes to the next field in which people write, or to one that they only click.
    #[cfg(feature = "bench")]
    pub fn step_to_kind(&mut self, is_written: bool) {
        // Not all pages have both.
        for _ in 0..100 {
            if !self.step_field(true) {
                return;
            }
            let kind = self.active_spot().and_then(|spot| self.kind_of(spot));
            let fits = match kind {
                Some(Kind::Text { .. }) => is_written,
                Some(Kind::CheckBox) => !is_written,
                _ => false,
            };
            if fits {
                return;
            }
        }
    }

    /// Types a letter, the way the input of the window does it. Returns `false` if there is no field.
    #[cfg(any(test, feature = "bench"))]
    pub fn type_letter(&mut self, c: char) -> bool {
        let writing = self.filling.active.as_ref().and_then(|a| a.writing.clone());
        let Some(Writing {
            text,
            anchor,
            cursor,
            ..
        }) = writing
        else {
            return false;
        };
        let (from, to) = (anchor.min(cursor), anchor.max(cursor));
        let new = [&text[..from], &c.to_string(), &text[to..]].concat();
        let before = self.filling.asked;
        self.field_typed(&new, from + c.len_utf8());
        // Nothing new comes if the letter does not fit in.
        self.filling.asked != before
    }

    /// Goes to a field or switches it, because somebody uses a program that reads the screen.
    pub(super) fn use_field(&mut self, spot: Spot) {
        if self.may_fill() != Some(true) {
            return;
        }
        self.go_to_field(spot);
        if let Some(Kind::CheckBox | Kind::Radio { .. }) = self.kind_of(spot) {
            self.switch(spot, false);
        }
        self.reveal_field(spot);
    }

    /// Writes into a field, for the same reason.
    pub(super) fn set_field(&mut self, spot: Spot, text: &str) {
        if self.may_fill() != Some(true) {
            return;
        }
        if self.active_spot() != Some(spot) {
            self.go_to_field(spot);
        }
        self.field_typed(text, text.len());
        self.hand_over_text();
    }

    /// Asks for a picture of the active field, unless the last one is still right.
    fn want_field_picture(&mut self) {
        let Some(target) = self.field_target() else {
            return;
        };
        let (Some(document), Some(active)) = (&self.document, &mut self.filling.active) else {
            return;
        };
        if active.target.as_ref() == Some(&target) {
            return;
        }
        let Some(field) = document.edits.form().field(active.spot.field) else {
            return;
        };
        let now = match &active.writing {
            Some(writing) => FieldValue::text(writing.text.as_str()),
            None => active.now.clone(),
        };
        let is_button = matches!(field.kind, Kind::CheckBox | Kind::Radio { .. });
        // As long as nothing has been in the field, the page shows what is below it.
        let is_covered = active.before.is_empty() && field.is_blank();
        let has_picture = active.picture.is_some();
        active.target = Some(target.clone());
        if is_button || is_covered && now.is_empty() && !has_picture {
            return;
        }
        self.filling.asked += 1;
        let without = (!is_covered).then(|| {
            Arc::new(Changes {
                hidden_fields: [active.spot.field].into(),
                ..document.edits.changes()
            })
        });
        let wanted = Wanted {
            number: self.filling.asked,
            target,
            value: now,
            moved: active
                .writing
                .as_ref()
                .map_or([0.0; 2], |writing| writing.moved),
            without,
        };
        if let Some(painter) = &self.filling.painter {
            painter.want(wanted);
        }
    }

    /// Returns how large and where the active field is shown.
    fn field_target(&self) -> Option<Target> {
        let document = self.document.as_ref()?;
        let spot = self.active_spot()?;
        let field = document.edits.form().field(spot.field)?;
        let widget = field.widgets.get(spot.widget as usize)?;
        let page = document.edits.map().shown(widget.page)?;
        let slot = document.viewer.layout().page(page)?;
        let shown = document.turn(page).area_shown(&rect(widget.area.bounds()));
        let scale = document.viewer.layout().scale();
        let pages = document.edits.pages();
        let turned = pages.get(page as usize).map(|page| page.rotation);
        Some(Target {
            spot,
            page,
            size: slot.size,
            quarter_turns: turned.unwrap_or_default().quarters(),
            scale,
            area: Target::pixels(slot.size, scale, [shown.x0, shown.y0, shown.x1, shown.y1]),
            edit: document.edits.number(),
        })
    }

    /// Takes in a picture of the active field.
    pub(super) fn field_drawn(&mut self, generation: u64, number: u64, picture: Option<Picture>) {
        if self.document_of(generation).is_none() || number != self.filling.asked {
            return;
        }
        if let Some(active) = &mut self.filling.active {
            active.drawn = Some(number);
            if let Some(picture) = picture.filter(|picture| picture.target.spot == active.spot) {
                if let Some(ui) = self.ui.upgrade() {
                    ui.set_field_picture(picture.pixels.image());
                }
                active.picture = Some(picture);
            }
        }
        #[cfg(feature = "bench")]
        if let Some(bench) = &mut self.bench {
            bench.field_drawn();
        }
        self.show();
        self.redraw();
    }

    /// Brings the window in line with the form: where its fields are on the `visible` pages, and the
    /// one that the user is busy with.
    pub(super) fn show_form(&mut self, ui: &MainWindow, visible: &Range<u32>) {
        self.show_spots(ui, visible);
        self.want_field_picture();
        let Some(document) = &self.document else {
            return;
        };
        let Some(active) = &self.filling.active else {
            ui.set_fills_field(false);
            ui.set_shows_field_picture(false);
            ui.set_shows_choices(false);
            return;
        };
        let (Some((_, area)), Some(field)) = (
            self.field_on_screen(active.spot),
            document.edits.form().field(active.spot.field),
        ) else {
            return;
        };
        let value = active.value(field);
        let relative = |area: Rect| {
            Area::from(Rect {
                x: area.x - self.origin.x,
                y: area.y - self.origin.y,
                ..area
            })
        };
        ui.set_active_field(FieldSpot {
            area: relative(snapped(area)),
            active: true,
            ..spot_of(field, active.spot, &value)
        });
        ui.set_field_writes(active.writing.is_some());
        let (is_multiline, is_secret) = match field.kind {
            Kind::Text {
                is_multiline,
                is_password,
                ..
            } => (is_multiline, is_password),
            _ => (false, false),
        };
        ui.set_field_multiline(is_multiline);
        ui.set_field_secret(is_secret);
        ui.set_fills_field(true);

        if let Some(picture) = &active.picture
            && let Some(slot) = document.viewer.layout().page(picture.target.page)
        {
            // After a zoom, the last one is stretched until there is a sharp one.
            let share = slot.rect.width
                / f64::from(
                    blatt_render::TileGrid::whole_page(slot.size, picture.target.scale).width_px,
                );
            let [x, y, width, height] = picture.target.area.map(|side| f64::from(side) * share);
            ui.set_field_picture_area(relative(Rect::new(
                slot.rect.x + x,
                slot.rect.y + y,
                width,
                height,
            )));
        }
        ui.set_shows_field_picture(active.picture.is_some());

        // Caret and letters move together, so this waits for a picture that is on its way.
        let is_drawn = active.drawn == Some(self.filling.asked) || active.picture.is_none();
        if is_drawn {
            self.show_caret(ui, document, active, &relative);
        }
        ui.set_shows_field_caret(active.writing.is_some());

        ui.set_shows_choices(active.is_open);
        if active.is_open {
            let options = field.kind.options();
            let labels = options
                .iter()
                .map(|option| SharedString::from(&*option.label));
            // A new list makes new elements, and the user can have scrolled through them.
            if !ui.get_choices().iter().eq(labels.clone()) {
                let labels: Vec<SharedString> = labels.collect();
                ui.set_choices(ModelRc::from(Rc::new(VecModel::from(labels))));
            }
            let current = match &value {
                FieldValue::Options { chosen, .. } => chosen.first().map(|nth| *nth as i32),
                _ => None,
            };
            ui.set_current_choice(current.unwrap_or(-1));
            let view = document.viewer.viewport();
            ui.set_choices_subject(Area::from(Rect {
                x: area.x - view.x,
                y: area.y - view.y,
                ..area
            }));
        }
    }

    /// Returns the page with the field that the user is writing in, and where something is there that
    /// has these sides in the field. Nothing of it is beside the field, however long the text is.
    fn in_field_on_screen(
        &self,
        document: &Opened,
        active: &Active,
        [left, bottom, right, top]: [f32; 4],
    ) -> Option<(u32, Rect)> {
        let field = document.edits.form().field(active.spot.field)?;
        let widget = field.widgets.get(active.spot.widget as usize)?;
        let page = document.edits.map().shown(widget.page)?;
        let moved = active.writing.as_ref()?.moved;
        let style = &widget.style;
        let corner = |x: f32, y: f32| {
            let x = (x + moved[0]).clamp(0.0, style.width);
            let y = (y + moved[1]).clamp(0.0, style.height);
            style.on_page(x, y)
        };
        let (a, b) = (corner(left, bottom), corner(right, top));
        let sides = [
            a[0].min(b[0]),
            a[1].min(b[1]),
            a[0].max(b[0]),
            a[1].max(b[1]),
        ];
        Some((page, on_screen(document, page, sides)?))
    }

    /// Returns where the caret is, as a line without width.
    fn caret_on_screen(&self, document: &Opened, active: &Active) -> Option<(u32, Rect)> {
        let cursor = active.writing.as_ref()?.cursor;
        let [x, bottom, top] = self.field_layout()?.caret(cursor);
        self.in_field_on_screen(document, active, [x, bottom, x, top])
    }

    /// Puts caret and selection where the letters of the picture are.
    fn show_caret(
        &self,
        ui: &MainWindow,
        document: &Opened,
        active: &Active,
        relative: &impl Fn(Rect) -> Area,
    ) {
        let (Some(writing), Some(layout)) = (&active.writing, self.field_layout()) else {
            ui.set_field_selection(ModelRc::default());
            return;
        };
        if let Some((_, mut caret)) = self.caret_on_screen(document, active) {
            let width = f64::from(self.view.scale).round().max(1.0);
            // On a page that is turned, it can lie on its side.
            if caret.width < caret.height {
                caret = Rect::new(
                    (caret.x - width / 2.0).round(),
                    caret.y,
                    width,
                    caret.height,
                );
            } else {
                caret = Rect::new(caret.x, (caret.y - width / 2.0).round(), caret.width, width);
            }
            ui.set_field_caret(relative(caret));
        }
        let (from, to) = (
            writing.anchor.min(writing.cursor),
            writing.anchor.max(writing.cursor),
        );
        let areas = match from < to {
            true => layout.areas(from, to),
            false => Vec::new(),
        };
        let areas: Vec<Area> = areas
            .into_iter()
            .filter_map(|sides| self.in_field_on_screen(document, active, sides))
            .map(|(_, area)| relative(area))
            .collect();
        if !ui.get_field_selection().iter().eq(areas.iter().cloned()) {
            ui.set_field_selection(ModelRc::from(Rc::new(VecModel::from(areas))));
        }
    }

    fn show_spots(&mut self, ui: &MainWindow, visible: &Range<u32>) {
        let Some(document) = &self.document else {
            return;
        };
        let edits = &document.edits;
        let first = document.viewer.layout().page(visible.start);
        let place = first.map(|slot| {
            let moved = Rect::new(
                slot.rect.x - self.origin.x,
                slot.rect.y - self.origin.y,
                slot.rect.width,
                slot.rect.height,
            );
            (moved, document.viewer.layout().scale())
        });
        let shown = Shown {
            pages: visible.clone(),
            place,
            edit: edits.number(),
            active: self.active_spot(),
            form: Arc::as_ptr(edits.form()),
            is_allowed: self.may_fill() != Some(false),
        };
        // That is so for every frame while the user scrolls.
        if self.filling.shown.as_ref() == Some(&shown) {
            return;
        }
        let spots = self.field_spots(visible);
        self.filling.shown = Some(shown);
        rows::replace(&self.field_spots, &spots);
        ui.set_field_spots(ModelRc::from(Rc::clone(&self.field_spots)));
    }

    /// Returns the fields on the `visible` pages as the window shows them.
    pub(super) fn field_spots(&self, visible: &Range<u32>) -> Vec<FieldSpot> {
        let Some(document) = &self.document else {
            return Vec::new();
        };
        let edits = &document.edits;
        let form = edits.form();
        if form.fields.is_empty() {
            return Vec::new();
        }
        let is_allowed = self.may_fill() != Some(false);
        let active = self.active_spot();
        let mut spots = Vec::new();
        for page in visible.clone() {
            let source = edits.map().in_file(page);
            let on_page = source.map_or(&[][..], |source| form.on_page(source));
            spots.extend(on_page.iter().filter_map(|&(id, widget)| {
                let field = form.field(id).filter(|field| field.kind.is_fillable())?;
                let spot = Spot { field: id, widget };
                let area = field.widgets.get(widget as usize)?.area.bounds();
                let area = snapped(on_screen(document, page, area)?);
                let mut shown = spot_of(field, spot, edits.value(id)?);
                shown.area = Area::from(Rect {
                    x: area.x - self.origin.x,
                    y: area.y - self.origin.y,
                    ..area
                });
                shown.locked |= !is_allowed;
                shown.active = active == Some(spot);
                Some(shown)
            }));
        }
        spots
    }
}

/// Returns whole device pixels, so that the color of a field has sharp edges.
fn snapped(area: Rect) -> Rect {
    let (left, top) = (area.x.round(), area.y.round());
    Rect::new(
        left,
        top,
        area.right().round() - left,
        area.bottom().round() - top,
    )
}

/// Describes a field with this value for the window, but for where it is.
fn spot_of(field: &Field, spot: Spot, value: &FieldValue) -> FieldSpot {
    let widget = field.widgets.get(spot.widget as usize);
    let kind = match field.kind {
        Kind::CheckBox => FieldKind::Check,
        Kind::Radio { .. } => FieldKind::Radio,
        Kind::Combo { .. } => FieldKind::Combo,
        Kind::List { .. } => FieldKind::List,
        _ => FieldKind::Text,
    };
    let text = match field.kind {
        Kind::Text {
            is_password: true, ..
        } => {
            let count = field.shown(value).chars().count();
            "•".repeat(count)
        }
        // Each of the buttons says what it is for.
        Kind::Radio { .. } => widget.map_or(String::new(), |widget| widget.label.to_string()),
        _ => field.shown(value).to_string(),
    };
    FieldSpot {
        field: spot.field as i32,
        place: spot.widget as i32,
        kind,
        area: Area::default(),
        label: field.label.as_ref().into(),
        value: text.into(),
        on: field.is_on(spot.widget as usize, value),
        locked: !field.is_open(),
        required: field.is_required,
        active: false,
    }
}

#[cfg(test)]
mod tests {
    use std::path::Path;
    use std::time::{Duration, Instant};

    use blatt_pdf::{Original, PdfFile};
    use blatt_testkit::form::{self, place, sample};
    use blatt_testkit::locked;
    use slint::platform::WindowEvent;
    use slint::{ComponentHandle, PhysicalSize};

    use super::*;
    use crate::app::save::Next;
    use crate::app::{APP, headless};
    use crate::document::tests::TempFile;
    use crate::ui::Answer;

    fn spot(field: FieldId, widget: u32) -> Spot {
        Spot { field, widget }
    }

    impl App {
        /// Opens a file and waits until its form can be filled in, without any tools.
        fn open_form(&mut self, file: &Path) {
            self.open(file.into());
            self.wait_until("it is open", |app| app.shows(file));
            self.read_navigation();
            self.wait_until("the form is ready", |app| app.may_fill().is_some());
        }

        /// Returns the middle of a field in logical pixels of the view.
        fn middle_of(&self, spot: Spot) -> (f32, f32) {
            let (_, area) = self.field_on_screen(spot).unwrap();
            let view = self.document.as_ref().unwrap().viewer.viewport();
            let middle = area.center();
            let scale = f64::from(self.view.scale);
            (
                ((middle.x - view.x) / scale) as f32,
                ((middle.y - view.y) / scale) as f32,
            )
        }

        fn click(&mut self, spot: Spot) {
            let at = self.middle_of(spot);
            self.click_at(at, false);
        }

        fn click_at(&mut self, at: (f32, f32), ctrl: bool) {
            self.press(at, false, ctrl);
            self.release();
        }

        /// Types one letter after the other, the way the input of the window does it.
        fn type_in(&mut self, text: &str) {
            assert!(self.field_layout().is_some(), "nobody can write here");
            for c in text.chars() {
                self.type_letter(c);
            }
        }

        fn key(&mut self, key: impl Into<char>) -> bool {
            self.field_key(&key.into().to_string(), false, false, false)
        }

        fn value_of(&self, field: FieldId) -> FieldValue {
            let edits = &self.document.as_ref().unwrap().edits;
            edits.value(field).unwrap().clone()
        }

        fn is_filling(&self) -> bool {
            self.filling.active.is_some()
        }

        fn save_and_wait(&mut self) {
            self.run(Command::Save);
            self.wait_until("it is saved", |app| !app.saving_is_busy());
        }
    }

    fn text(text: &str) -> FieldValue {
        FieldValue::text(text)
    }

    fn on(widget: u32) -> FieldValue {
        FieldValue::Button(Some(widget))
    }

    /// Opens a form in an application without a screen.
    fn opened(name: &str, data: &[u8]) -> (App, MainWindow, TempFile) {
        let file = TempFile::new(name, data);
        let (mut app, ui) = headless::start();
        app.open_form(&file.0);
        (app, ui, file)
    }

    /// Presses a key the way the system does it, so that it gets to what has the keyboard.
    fn press_in_window(app: App, ui: &MainWindow, key: impl Into<SharedString>) -> App {
        let text = key.into();
        APP.with(|place| *place.borrow_mut() = Some(app));
        slint::platform::update_timers_and_animations();
        for event in [
            WindowEvent::WindowActiveChanged(true),
            WindowEvent::KeyPressed { text: text.clone() },
            WindowEvent::KeyReleased { text },
        ] {
            ui.window().dispatch_event(event);
        }
        APP.with(|place| place.borrow_mut().take()).unwrap()
    }

    /// Scrolls on until a field is out of view.
    fn leave_behind(mut app: App, ui: &MainWindow, spot: Spot) -> App {
        for _ in 0..6 {
            app = press_in_window(app, ui, Key::PageDown);
        }
        // Nobody draws frames here, which would move the view.
        let start = Instant::now();
        while app.is_field_in_view(spot) {
            assert!(start.elapsed() < Duration::from_secs(5));
            app.step();
        }
        app
    }

    /// Returns what a file on the disk has in a field.
    fn saved(file: &TempFile, field: FieldId) -> FieldValue {
        let data = std::fs::read(&file.0).unwrap();
        let original = Original::open(&PdfFile::new(data)).unwrap();
        original.form().field(field).unwrap().value.clone()
    }

    #[test]
    fn a_form_is_filled_in_with_mouse_and_keyboard() {
        let (mut app, ui, file) = opened("fill.pdf", &sample());
        assert!(!app.is_editing() && !ui.get_unsaved());
        // All but the locked one have a color.
        let spots: Vec<FieldSpot> = ui.get_field_spots().iter().collect();
        assert_eq!(spots.iter().filter(|spot| !spot.locked).count(), 11);
        assert_eq!(spots[0].label, "Full name");

        app.click(spot(place::NAME, 0));
        assert!(ui.get_fills_field() && ui.get_field_writes());
        assert_eq!(ui.get_field_draft(), "Old Name");
        app.select_all_in_field();
        app.type_in("Eva");
        assert!(ui.get_unsaved(), "a draft is a change");
        assert_eq!(app.value_of(place::NAME), text("Old Name"));
        assert!(app.key(Key::Tab));
        assert_eq!(app.value_of(place::NAME), text("Eva"));
        assert_eq!(app.active_spot(), Some(spot(place::NOTES, 0)));
        app.type_in("one\ntwo");
        assert!(app.key(Key::Tab) && app.key(' '));
        assert_eq!(app.value_of(place::AGREE), on(0));
        assert!(app.key(Key::Tab) && app.key(Key::DownArrow));
        assert_eq!(app.value_of(place::COLOR), on(1));
        assert!(app.key(Key::DownArrow) && app.key(Key::DownArrow));
        assert_eq!(app.value_of(place::COLOR), on(0));
        assert!(app.key(Key::Tab) && app.key('f'));
        assert!(app.key(Key::Tab) && app.key(Key::DownArrow) && app.key(Key::DownArrow));
        assert_eq!(app.value_of(place::COUNTRY), FieldValue::option(Some(1)));
        for field in [place::SECRET, place::CODE, place::CITY] {
            assert!(app.key(Key::Tab));
            assert_eq!(app.active_spot(), Some(spot(field, 0)));
        }
        app.type_in("Ulm");
        // Behind the last one, the key goes on through the window, and back to the first then.
        assert!(!app.key(Key::Tab) && !app.is_filling());
        assert!(!app.step_field(true) && app.step_field(false));
        assert_eq!(app.active_spot(), Some(spot(place::CODE, 0)));

        app.save_and_wait();
        assert!(
            !ui.get_unsaved() && app.is_filling(),
            "whoever saves can go on"
        );
        for (field, value) in [
            (place::NAME, text("Eva")),
            (place::NOTES, text("one\ntwo")),
            (place::AGREE, on(0)),
            (place::COLOR, on(0)),
            (place::COUNTRY, FieldValue::option(Some(1))),
            (place::TOPICS, FieldValue::option(Some(1))),
            (place::CITY, text("Ulm")),
        ] {
            assert_eq!(saved(&file, field), value, "{field}");
        }
    }

    impl App {
        fn select_all_in_field(&mut self) {
            let writing = self
                .filling
                .active
                .as_ref()
                .and_then(|a| a.writing.as_ref());
            let end = writing.unwrap().text.len();
            self.field_moved(0, end);
        }
    }

    #[test]
    fn everything_that_is_done_in_a_field_is_one_step() {
        let (mut app, ui, _file) = opened("fill-undo.pdf", &sample());
        app.click(spot(place::CITY - 1, 0));
        assert!(!app.is_filling(), "it is locked");
        app.click(spot(place::NOTES, 0));
        app.type_in("many letters");
        app.click(spot(place::COLOR, 1));
        assert_eq!(app.value_of(place::COLOR), on(1));
        for _ in 0..4 {
            app.key(Key::DownArrow);
        }
        assert_eq!(app.value_of(place::COLOR), on(2));
        // Undoing takes back the steps with the keys, then the click, and then the whole text.
        assert!(app.field_key("z", true, false, false));
        assert_eq!(app.value_of(place::COLOR), on(1));
        app.run(Command::Undo);
        assert_eq!(app.value_of(place::COLOR), FieldValue::Button(None));
        assert_eq!(app.value_of(place::NOTES), text("many letters"));
        app.run(Command::Undo);
        assert!(app.value_of(place::NOTES).is_empty() && !ui.get_unsaved());
        for _ in 0..3 {
            app.run(Command::Redo);
        }
        assert_eq!(app.value_of(place::COLOR), on(2));
        assert_eq!(app.value_of(place::NOTES), text("many letters"));

        // As long as somebody has written something, the key is about that.
        app.click(spot(place::NAME, 0));
        app.type_in("x");
        assert!(!app.field_key("z", true, false, false) && app.is_filling());
        // And what they give up has never been there.
        assert!(app.key(Key::Escape) && !app.is_filling());
        assert_eq!(app.value_of(place::NAME), text("Old Name"));
    }

    #[test]
    fn letters_are_letters_while_somebody_writes() {
        let (mut app, _ui, _file) = opened("fill-keys.pdf", &sample());
        app.click(spot(place::NAME, 0));
        for key in "ehuns1 mr".chars() {
            assert!(!app.key(key), "{key} belongs to the text");
        }
        for key in [Key::LeftArrow, Key::Home, Key::Delete, Key::Backspace] {
            assert!(!app.key(key));
        }
        // In a list, they go to an option.
        app.click(spot(place::COUNTRY, 0));
        assert!(app.key('s') && app.key(Key::Return) && app.key(Key::Return));
        assert_eq!(app.value_of(place::COUNTRY), FieldValue::option(Some(3)));
    }

    #[test]
    fn writing_goes_on_where_the_field_is() {
        let (mut app, ui, _file) = opened("fill-scroll.pdf", &sample());
        ui.window().set_size(PhysicalSize::new(1000, 900));
        ui.show().unwrap();
        let name = spot(place::NAME, 0);
        app.click(name);
        for _ in 0..6 {
            app.run(Command::ZoomIn);
        }
        app = press_in_window(app, &ui, Key::End);
        app = press_in_window(app, &ui, "1");
        assert_eq!(ui.get_field_draft(), "Old Name1");
        app = leave_behind(app, &ui, name);
        assert!(app.is_filling() && app.has_field_draft());
        // Nothing of it is a step of its own.
        assert_eq!(app.value_of(place::NAME), text("Old Name"));
        // The keyboard is still in the field, although nobody sees it.
        app = press_in_window(app, &ui, "2");
        assert_eq!(ui.get_field_draft(), "Old Name12");
        assert!(app.is_field_in_view(name) && app.is_filling());
        app.finish_field(false);
        assert_eq!(app.value_of(place::NAME), text("Old Name12"));
        app.run(Command::Undo);
        assert_eq!(app.value_of(place::NAME), text("Old Name"));

        let box_to_tick = spot(place::AGREE, 0);
        app.step_field(true);
        app.step_field(true);
        assert_eq!(app.active_spot(), Some(box_to_tick));
        app = leave_behind(app, &ui, box_to_tick);
        app = press_in_window(app, &ui, " ");
        assert_eq!(app.value_of(place::AGREE), on(0));
        assert!(app.is_field_in_view(box_to_tick));
    }

    #[test]
    fn only_what_fits_gets_in_and_the_user_hears_about_it() {
        let (mut app, ui, _file) = opened("fill-limits.pdf", &sample());
        app.click(spot(place::CODE, 0));
        app.type_in("123456789");
        assert_eq!(ui.get_field_draft(), "12345678");
        assert_eq!(ui.get_notice(), "There is room for 8 characters");
        app.click(spot(place::NOTES, 0));
        app.type_in("aж");
        assert_eq!(ui.get_field_draft(), "a");
        assert_eq!(ui.get_notice(), "The font of this form cannot show “ж”");
        app.click(spot(place::SECRET, 0));
        app.type_in("sesame");
        assert!(app.key(Key::Return));
        assert_eq!(ui.get_notice(), "Passwords are not saved with the document");
        let shown = ui
            .get_field_spots()
            .iter()
            .find(|s| s.field == place::SECRET as i32);
        assert_eq!(shown.unwrap().value, "••••••");
    }

    #[test]
    fn options_are_chosen_from_a_list() {
        let (mut app, ui, _file) = opened("fill-options.pdf", &sample());
        app.click(spot(place::COUNTRY, 0));
        assert!(ui.get_shows_choices());
        let shown: Vec<SharedString> = ui.get_choices().iter().collect();
        assert_eq!(shown, ["Germany", "France", "Italy", "Spain"]);
        app.choose(2);
        assert!(!ui.get_shows_choices() && app.is_filling());
        assert_eq!(app.value_of(place::COUNTRY), FieldValue::option(Some(2)));
        assert!(app.key(' ') && ui.get_shows_choices() && ui.get_current_choice() == 2);
        assert!(app.key(Key::Escape) && !ui.get_shows_choices() && app.is_filling());

        // The rows of the other one are in the page.
        app.click(spot(place::TOPICS, 0));
        let rows = app.active_rows().unwrap();
        let row = |app: &App, nth: u32| {
            let (x, y) = app.middle_of(spot(place::TOPICS, 0));
            let [_, bottom, _, top] = rows.area(nth, 0);
            let (_, area) = app.field_on_screen(spot(place::TOPICS, 0)).unwrap();
            let middle = f64::from((bottom + top) / 2.0 / 44.0 - 0.5) * area.height;
            (x, y - (middle / f64::from(app.view.scale)) as f32)
        };
        let (first, third) = (row(&app, 0), row(&app, 2));
        app.click_at(first, false);
        app.click_at(third, true);
        assert!(app.scroll_options(third, -60.0) && !app.scroll_options((0.0, 0.0), -60.0));
        app.finish_writing();
        let chosen = FieldValue::Options {
            chosen: [0, 2].into(),
            top: 1,
        };
        assert_eq!(app.value_of(place::TOPICS), chosen);
    }

    #[test]
    fn a_draft_is_an_unsaved_change_wherever_the_user_goes() {
        // Closing the window asks, and nothing is lost by cancelling.
        let (mut app, ui, file) = opened("fill-leave.pdf", &sample());
        app.click(spot(place::NOTES, 0));
        app.type_in("draft");
        assert!(!app.may_leave(Next::Quit) && ui.get_asks_question());
        assert_eq!(ui.get_question_first(), "Save");
        app.answer(Answer::Cancel);
        assert_eq!(app.value_of(place::NOTES), text("draft"));

        // While the disk is busy, somebody goes on writing and closes the window.
        app.run(Command::Save);
        app.click(spot(place::CODE, 0));
        app.type_in("99");
        assert!(!app.may_leave(Next::Quit));
        app.wait_until("the disk is free", |app| !app.saving_is_busy());
        assert!(ui.get_asks_question());
        assert_eq!(app.value_of(place::CODE), text("99"));
        app.answer(Answer::Cancel);
        assert_eq!(saved(&file, place::CODE), text(""));

        // The same once more with the key for saving.
        app.go_to_field(spot(place::CODE, 0));
        app.field_moved(2, 2);
        app.type_in("1");
        app.save_and_wait();
        assert_eq!(saved(&file, place::CODE), text("991"));
    }

    /// Three fields: one with letters that no font has, one with too much text, and a usual one.
    fn with_odd_texts() -> std::sync::Arc<[u8]> {
        let widget = "/Type /Annot /Subtype /Widget /F 4 /FT /Tx";
        let objects = [
            format!("<< {widget} /Rect [50 340 250 360] /T (a) /V <FEFF014100F30064017A> >>"),
            format!("<< {widget} /Rect [50 300 250 320] /T (b) /MaxLen 4 /V (abcdefgh) >>"),
            format!("<< {widget} /Rect [50 260 250 280] /T (c) >>"),
        ];
        let entries = format!("{} /Fields [@0 @1 @2]", form::FONTS);
        let page = ("/MediaBox [0 0 300 400]", &[0, 1, 2][..]);
        form::file(&entries, &[page], &objects)
    }

    #[test]
    fn what_the_file_has_goes_on_without_any_loss() {
        let (mut app, ui, file) = opened("fill-odd.pdf", &with_odd_texts());
        ui.window().set_size(PhysicalSize::new(1000, 900));
        ui.show().unwrap();
        // Nobody waits for the changed file in between.
        app.click(spot(0, 0));
        let boxes = "The font of this form cannot show “Ł”, “ź”, so boxes take their place";
        assert_eq!(ui.get_notice(), boxes);
        app = press_in_window(app, &ui, Key::End);
        app = press_in_window(app, &ui, "x");
        assert_eq!(ui.get_field_draft(), "Łódźx");
        app = press_in_window(app, &ui, Key::Return);
        assert_eq!(ui.get_notice(), boxes);

        app.click(spot(1, 0));
        app = press_in_window(app, &ui, Key::End);
        app = press_in_window(app, &ui, "x");
        assert_eq!(ui.get_notice(), "There is room for 4 characters");
        app = press_in_window(app, &ui, Key::Backspace);
        assert_eq!(ui.get_field_draft(), "abcdefg");
        app = press_in_window(app, &ui, Key::Return);

        app.click(spot(2, 0));
        app.type_in("usual");
        // Saved while somebody writes, and then the window closes.
        app.save_and_wait();
        assert!(!ui.get_asks_question() && !app.has_field_draft());
        for (id, words) in [(0, "Łódźx"), (1, "abcdefg"), (2, "usual")] {
            assert_eq!(app.value_of(id), text(words));
            assert_eq!(saved(&file, id), text(words));
        }
        assert!(app.may_leave(Next::Quit));

        // All of it can be taken back, and closing saves what comes then.
        app.click(spot(0, 0));
        for _ in 0..3 {
            app.run(Command::Undo);
        }
        assert_eq!(app.value_of(0), text("Łódź"));
        app.click(spot(1, 0));
        app.field_moved(0, 3);
        app.field_typed("defgh", 0);
        assert!(!app.may_leave(Next::Quit) && ui.get_asks_question());
        app.answer(Answer::First);
        app.wait_until("it is saved", |app| !app.saving_is_busy());
        assert!(!ui.get_asks_question() && ui.get_error_title().is_empty());
        for (id, words) in [(0, "Łódź"), (1, "defgh"), (2, "")] {
            assert_eq!(saved(&file, id), text(words));
        }
    }

    #[test]
    fn nobody_is_told_that_changes_are_there_if_they_are_not() {
        let (mut app, ui, file) = opened("fill-impossible.pdf", &sample());
        let before = std::fs::read(&file.0).unwrap();
        // No window can do that.
        app.edit(|edits| edits.execute(Box::new(FillField::new(place::LOCKED, 0, text("x")))));
        assert!(!app.may_leave(Next::Quit) && ui.get_asks_question());
        app.answer(Answer::First);
        app.wait_until("it has failed", |app| {
            !app.saving_is_busy() && !app.document.as_ref().unwrap().edits.is_unsaved()
        });
        assert!(!ui.get_asks_question());
        assert_eq!(app.value_of(place::LOCKED), text("fixed"));
        assert_eq!(std::fs::read(&file.0).unwrap(), before);
    }

    #[test]
    fn a_draft_is_not_lost_to_another_document() {
        let (mut app, ui, file) = opened("fill-a.pdf", &sample());
        let other = TempFile::new("fill-b.pdf", &sample());
        app.open(other.0.clone());
        app.click(spot(place::NOTES, 0));
        app.type_in("draft");
        app.wait_until("somebody is asked", |app| {
            ui.get_asks_question() || app.shows(&other.0)
        });
        assert!(ui.get_asks_question() && app.shows(&file.0));
        assert_eq!(app.value_of(place::NOTES), text("draft"));
        app.answer(Answer::Second);
        assert!(app.shows(&other.0) && !app.is_filling());

        // What has been there already is given up with the answer, but not what comes after it.
        let (mut app, ui, _file) = opened("fill-c.pdf", &sample());
        app.click(spot(place::NOTES, 0));
        app.type_in("first");
        app.open(other.0.clone());
        app.answer(Answer::Second);
        app.click(spot(place::CODE, 0));
        app.type_in("2");
        app.wait_until("somebody is asked again", |app| {
            ui.get_asks_question() || app.shows(&other.0)
        });
        assert!(ui.get_asks_question());
        assert_eq!(app.value_of(place::CODE), text("2"));
    }

    #[test]
    fn what_is_printed_has_the_draft() {
        let (mut app, _ui, _file) = opened("fill-print.pdf", &sample());
        app.click(spot(place::NOTES, 0));
        app.type_in("on paper");
        app.finish_writing();
        let document = app.document.as_ref().unwrap();
        let printed = document.edits.snapshot(document.latest.numbered_file());
        let original = Original::open(&printed.file().unwrap()).unwrap();
        let value = &original.form().field(place::NOTES).unwrap().value;
        assert_eq!(*value, text("on paper"));
    }

    #[test]
    fn passwords_do_not_get_to_the_disk() {
        let (mut app, _ui, file) = opened("fill-secret.pdf", &sample());
        app.click(spot(place::SECRET, 0));
        app.type_in("sesame");
        app.click(spot(place::CODE, 0));
        app.type_in("7");
        app.save_and_wait();
        let data = std::fs::read(&file.0).unwrap();
        assert!(!String::from_utf8_lossy(&data).contains("sesame"));
        let original = Original::open(&PdfFile::new(data)).unwrap();
        assert!(
            original
                .form()
                .field(place::SECRET)
                .unwrap()
                .value
                .is_empty()
        );
        // The window still shows that there is something.
        assert_eq!(app.value_of(place::SECRET), text("sesame"));
    }

    #[test]
    fn the_author_can_forbid_it_or_allow_nothing_else() {
        for (nth, may_fill, has_tools) in [(0, true, false), (2, false, true)] {
            let (kind, _, data) = locked::FORMS[nth];
            let file = TempFile::new(&format!("fill-rights{nth}.pdf"), data);
            let (mut app, ui) = headless::start();
            app.open(file.0.clone());
            app.wait_until("it is open", |app| app.shows(&file.0));
            app.read_navigation();
            app.wait_until("the form is known", |app| {
                app.form().is_some_and(|form| !form.fields.is_empty())
            });
            app.click(spot(0, 0));
            app.wait_until("something happens", |app| {
                app.is_filling() || !ui.get_notice().is_empty()
            });
            assert_eq!(app.is_filling(), may_fill, "{kind}");
            if !may_fill {
                assert!(
                    ui.get_notice().contains("does not allow"),
                    "{}",
                    ui.get_notice()
                );
            }
            if may_fill {
                app.select_all_in_field();
                app.type_in("New value");
                app.save_and_wait();
                // It opens as before, and has the new value for everybody who may read it.
                assert_eq!(saved(&file, 0), text("New value"));
                let data = std::fs::read(&file.0).unwrap();
                let source = crate::text::Source::new(PdfFile::new(data));
                let permissions = source.permissions();
                assert!(permissions.fill && !permissions.annotate && !permissions.arrange);
            }
            app.discard_field();
            ui.set_notice("".into());
            app.run(Command::ToggleEditing);
            app.wait_until("it is clear whether there are tools", |app| {
                app.is_editing() || !ui.get_notice().is_empty()
            });
            assert_eq!(app.is_editing(), has_tools);
        }
    }

    #[test]
    fn fields_go_along_with_their_pages() {
        let (mut app, _ui, file) = opened("fill-pages.pdf", &sample());
        app.run(Command::ToggleEditing);
        app.wait_until("it can be changed", App::is_editing);
        app.click(spot(place::NOTES, 0));
        app.type_in("here");
        app.run(Command::RotateRight);
        assert_eq!(app.value_of(place::NOTES), text("here"));
        // It lies on its side now, and can be changed all the same.
        app.click(spot(place::NOTES, 0));
        assert!(app.is_filling());
        app.type_in("!");
        app.run(Command::MovePagesDown);
        assert_eq!(app.field_on_screen(spot(place::NOTES, 0)).unwrap().0, 1);
        app.jump_to_page(1);
        app.run(Command::DeletePages);
        assert!(app.field_on_screen(spot(place::NOTES, 0)).is_none());
        app.save_and_wait();
        let data = std::fs::read(&file.0).unwrap();
        let original = Original::open(&PdfFile::new(data)).unwrap();
        assert_eq!(original.form().fields.len(), 1);
        // With the page, everything in it comes back, also after saving.
        app.run(Command::Undo);
        assert_eq!(app.value_of(place::NOTES), text("here!"));
        app.save_and_wait();
        // The pages have changed places, and with them their fields.
        let data = std::fs::read(&file.0).unwrap();
        let original = Original::open(&PdfFile::new(data)).unwrap();
        let mut fields = original.form().fields.iter();
        let notes = fields.find(|field| &*field.name == "notes");
        assert_eq!(notes.unwrap().value, text("here!"));
    }

    #[test]
    fn fields_without_a_picture_are_drawn_when_the_file_opens() {
        let widget = "/Type /Annot /Subtype /Widget /Rect [50 340 250 360] /F 4";
        let objects = [format!("<< {widget} /FT /Tx /T (a) /V (hidden) >>")];
        let page = ("/MediaBox [0 0 300 400]", &[0][..]);
        let data = form::file(&format!("{} /Fields [@0]", form::FONTS), &[page], &objects);
        let (mut app, ui, file) = opened("fill-undrawn.pdf", &data);
        app.wait_until("it is drawn", |app| {
            app.document.as_ref().unwrap().latest.numbered_file().0 > 0
        });
        let document = app.document.as_ref().unwrap();
        let (_, shown) = document.latest.numbered_file();
        let original = Original::open(&shown).unwrap();
        assert_eq!(original.form().undrawn().count(), 0);
        // Nobody has changed anything, and a copy is the same file.
        assert!(!ui.get_unsaved());
        let copy = document.edits.snapshot(document.latest.numbered_file());
        assert_eq!(copy.file_to_save().unwrap().data()[..], data[..]);
        assert_eq!(std::fs::read(&file.0).unwrap()[..], data[..]);
    }

    #[test]
    fn a_certificate_can_allow_filling_in_without_a_question() {
        let widget = "/Type /Annot /Subtype /Widget /F 4";
        let sign = |level: u32| {
            format!(
                "<< /Type /Sig /Contents (x) /ByteRange [0 1 2 3] /Reference [<< /TransformMethod \
                 /DocMDP /TransformParams << /P {level} >> >>] >>"
            )
        };
        for (level, is_asked) in [(1, true), (2, false)] {
            let objects = [
                format!("<< {widget} /Rect [50 340 250 360] /FT /Tx /T (a) >>"),
                sign(level),
                format!("<< {widget} /Rect [50 300 250 320] /FT /Tx /T (b) /V (old) >>"),
            ];
            let page = ("/MediaBox [0 0 300 400]", &[0, 2][..]);
            let form = format!("{} /Fields [@0 @2]", form::FONTS);
            let catalog = "/Perms << /DocMDP 4 0 R >>";
            let data = form::file_with(&form, &[page], &objects, catalog);
            let name = format!("fill-signed{level}.pdf");
            let (mut app, ui, file) = opened(&name, &data);
            app.click(spot(0, 0));
            app.type_in("new");
            app.run(Command::Save);
            assert_eq!(ui.get_asks_question(), is_asked, "{level}");
            if is_asked {
                continue;
            }
            app.wait_until("it is saved", |app| !app.saving_is_busy());
            assert!(std::fs::read(&file.0).unwrap().starts_with(&data));
            // Something that was there before would take the signature with it.
            app.click(spot(1, 0));
            app.type_in("er");
            app.run(Command::Save);
            assert!(ui.get_asks_question());
        }
    }

    #[test]
    fn forms_for_other_programs_say_so_once() {
        let objects = [form::stream("", "<xdp/>")];
        let page = ("/MediaBox [0 0 300 400]", &[][..]);
        let (mut app, ui, _file) = opened_any(
            "fill-xfa.pdf",
            &form::file("/Fields [] /XFA @0", &[page], &objects),
        );
        assert!(!app.step_field(true));
        assert!(ui.get_notice().contains("programs of Adobe"));
        ui.set_notice("".into());
        assert!(!app.step_field(true) && ui.get_notice().is_empty());
    }

    /// Opens a file that can have nothing to fill in.
    fn opened_any(name: &str, data: &[u8]) -> (App, MainWindow, TempFile) {
        let file = TempFile::new(name, data);
        let (mut app, ui) = headless::start();
        app.open(file.0.clone());
        app.wait_until("it is open", |app| app.shows(&file.0));
        app.read_navigation();
        app.wait_until("it has been read", |app| {
            app.document.as_ref().unwrap().outline.is_some()
        });
        (app, ui, file)
    }

    #[test]
    fn the_picture_of_a_field_follows_every_letter() {
        let (mut app, ui, _file) = opened("fill-picture.pdf", &sample());
        app.click(spot(place::NAME, 0));
        app.type_in("abc");
        app.wait_until("it is drawn", |app| {
            let active = app.filling.active.as_ref().unwrap();
            active.picture.is_some() && active.drawn == Some(app.filling.asked)
        });
        assert!(ui.get_shows_field_picture() && ui.get_shows_field_caret());
        let caret = ui.get_field_caret();
        let field = ui.get_active_field().area;
        assert!(caret.x > field.x && caret.x < field.x + field.width);
        assert!(caret.height > 5.0 && caret.width >= 1.0);
        // Zoomed in, there is a sharper one.
        let width = ui.get_field_picture().size().width;
        app.run(Command::ZoomIn);
        app.wait_until("it is drawn again", |app| {
            app.filling.active.as_ref().unwrap().drawn == Some(app.filling.asked)
        });
        assert!(app.is_filling() && ui.get_field_picture().size().width > width);
        ui.window().request_redraw();
    }
}
