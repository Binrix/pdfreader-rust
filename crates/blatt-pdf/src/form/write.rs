//! Works out what has to be different in a file so that its fields have other values, and other
//! pictures with them.
//!
//! An old value must not stay anywhere. It can be in the field and above it, in the picture, in a
//! second version with bold and colored letters, in entries that only one program knows, and in the
//! description of the form for programs of Adobe.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

use blatt_crypt::{decode_text, encode_text};
use hayro_syntax::Pdf;
use hayro_syntax::object::dict::keys::{
    ACRO_FORM, AP, AS, BTN, CH, CONTENTS, DR, DV, F, FIELDS, FONT, FT, I, M, N, NEED_APPEARANCES,
    RESOURCES, RV, TI, TX, V, XFA,
};
use hayro_syntax::object::{
    Array, Dict, MaybeRef, Object, ObjectIdentifier, Stream, String as PdfString,
};

use super::draw::Drawing;
use super::face::Source;
use super::style::{Style, raw};
use super::tree::{Picture, picture, texts};
use super::{Choice, Field, FieldId, FieldKind, FieldValue, Form, Node, Widget};
use crate::EditError;
use crate::traces::Entries;
use crate::value::Value;
use crate::write::Reference;

/// Entry of the catalog that has programs of Adobe draw the pages from the second description of the
/// form.
const NEEDS_RENDERING: &[u8] = b"NeedsRendering";
/// The flag of annotations that nobody gets to see.
const HIDDEN: i64 = 1 << 1;
/// All entries that the standard has for annotations, widgets and fields. Others can be a copy of the
/// value.
const KNOWN: [&[u8]; 45] = [
    b"Type",
    b"Subtype",
    b"Rect",
    b"Contents",
    b"P",
    b"NM",
    b"M",
    b"F",
    b"AP",
    b"AS",
    b"Border",
    b"C",
    b"StructParent",
    b"OC",
    b"AF",
    b"ca",
    b"CA",
    b"BM",
    b"Lang",
    b"H",
    b"MK",
    b"A",
    b"AA",
    b"BS",
    b"Parent",
    b"FT",
    b"Kids",
    b"T",
    b"TU",
    b"TM",
    b"Ff",
    b"V",
    b"DV",
    b"DA",
    b"Q",
    b"DS",
    b"RV",
    b"MaxLen",
    b"Opt",
    b"TI",
    b"I",
    b"Lock",
    b"SV",
    b"BE",
    b"PMD",
];
/// How deep lists and dictionaries of other programs are searched.
const DEPTH: u32 = 4;

/// What to change about the fields of a file.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Filling {
    /// Their new values.
    pub values: BTreeMap<FieldId, FieldValue>,
    /// Whether those without a picture get one, and those with an outdated one another.
    pub draws_fields: bool,
    /// Those that are not to be seen.
    pub hidden: BTreeSet<FieldId>,
    /// The pages that the new file has. Nobody needs a picture of a field on another one, and it
    /// would say what is in there.
    pub pages: HashSet<u32>,
}

/// How an object changes.
#[derive(Default)]
pub struct Change<'a> {
    pub entries: Entries<'a>,
    /// Entries that no standard knows, and that go.
    private: Vec<Vec<u8>>,
}

/// What a field says in the opened file, in all words that can stand for it.
struct Old {
    texts: Vec<String>,
    /// Whether these are only the names of states. The file has to go on naming them, in the pictures
    /// and for screen readers, whatever is switched on.
    are_states: bool,
}

impl Old {
    /// Returns whether a text is one of them.
    fn is(&self, text: &str) -> bool {
        let text = crate::existing::clean(text);
        let text = text.trim();
        !text.is_empty() && self.texts.iter().any(|old| old.trim() == text)
    }

    /// Returns whether one of them is somewhere in an object. References in there lead to other
    /// objects.
    fn is_in(&self, object: &Object<'_>, depth: u32) -> bool {
        let is_in = |item: MaybeRef<Object<'_>>| match item {
            MaybeRef::NotRef(item) => depth > 0 && self.is_in(&item, depth - 1),
            MaybeRef::Ref(_) => false,
        };
        match object {
            Object::String(text) => self.is(&decode_text(text.as_bytes())),
            Object::Name(name) => self.is(&String::from_utf8_lossy(name.as_ref())),
            Object::Array(list) => list.raw_iter().any(is_in),
            Object::Dict(dict) => dict.entries().any(|(_, entry)| is_in(entry)),
            _ => false,
        }
    }

    /// Returns what has to go from an object of the field because it says the same. The objects above
    /// it have other fields below them.
    fn traces_in<'a>(&self, dict: &Dict<'a>, is_above: bool) -> Change<'a> {
        let mut gone: Vec<&'static [u8]> = Vec::new();
        if !self.are_states {
            // What the form begins with is nobody's input. But if it is the same, nobody can tell.
            let usual = dict.get::<Object<'_>>(DV);
            let usual = usual.as_ref().map(texts).unwrap_or_default();
            gone.extend(usual.iter().any(|text| self.is(text)).then_some(DV));
            // And some programs note the value as a description once more.
            let about = dict.get::<PdfString<'_>>(CONTENTS);
            let is_same = about.is_some_and(|about| self.is(&decode_text(about.as_bytes())));
            gone.extend(is_same.then_some(CONTENTS));
        }
        if !is_above && dict.contains_key(M) {
            gone.push(M);
        }
        let keys = dict.entries().map(|(key, _)| key.as_ref().to_vec());
        let others = keys.filter(|key| !KNOWN.contains(&key.as_slice()));
        let copies = others.filter(|key| {
            let entry = dict.get::<Object<'_>>(key);
            entry.is_some_and(|entry| self.is_in(&entry, DEPTH))
        });
        Change {
            entries: gone.into_iter().map(|key| (key, None)).collect(),
            private: copies.collect(),
        }
    }
}

impl<'a> Change<'a> {
    /// Returns what becomes of `value`, which is a dictionary.
    pub fn apply(self, value: Value<'a>) -> Value<'a> {
        let mut value = value.amended(self.entries);
        if let Value::Dict(entries) = &mut value {
            entries.retain(|(key, _)| !self.private.contains(key));
        }
        value
    }
}

/// What is different then.
#[derive(Default)]
pub struct Filled<'a> {
    /// Objects of the opened file that change.
    pub changed: BTreeMap<ObjectIdentifier, Change<'a>>,
    /// Objects that only the new file has.
    pub added: Vec<(Reference, Value<'a>)>,
    /// Widgets that have been no objects of their own until now, by page and place in its list.
    pub moved: HashMap<(usize, usize), Reference>,
    /// The entries of the form that change, without its list of fields.
    pub form: Entries<'a>,
    /// Fields that are missing in that list: those of the opened file, and new ones.
    pub loose: BTreeSet<ObjectIdentifier>,
    pub new_fields: Vec<Reference>,
    /// Widgets of fields with another value, and the texts that they have had.
    pub refilled: HashSet<ObjectIdentifier>,
    pub overwritten: Vec<String>,
}

/// Returns whether the file would still have what nobody is to find there any more, if something
/// were only appended to it.
pub fn loses_values(form: &Form, values: &BTreeMap<FieldId, FieldValue>) -> bool {
    let had_value = |id: &FieldId| form.field(*id).is_some_and(|field| field.had_value);
    !values.is_empty() && form.has_xfa || values.keys().any(had_value)
}

/// Works out how to fill in the `form` of a file. `new` returns numbers for new objects.
///
/// # Errors
///
/// Returns [`EditError::InvalidChanges`] if a value does not fit its field.
pub fn fill<'a>(
    pdf: &'a Pdf,
    form: &Form,
    filling: &Filling,
    new: impl FnMut() -> Result<Reference, EditError>,
) -> Result<Filled<'a>, EditError> {
    let mut writer = Writer {
        pdf,
        form,
        pages: &filling.pages,
        new,
        filled: Filled::default(),
        fonts: HashMap::new(),
        has_boxes: false,
    };
    for (id, value) in &filling.values {
        let field = form.field(*id);
        let field = field.ok_or(EditError::InvalidChanges("a field that does not exist"))?;
        check(field, value)?;
        // One that goes with its pages takes its value along.
        if writer.is_there(field) {
            writer.fill(field, value)?;
        }
    }
    writer.hand_down(&filling.values);
    let undrawn = form.undrawn().filter(|id| !filling.values.contains_key(id));
    let undrawn: Vec<_> = undrawn.filter(|_| filling.draws_fields).collect();
    for id in &undrawn {
        let Some(field) = form.field(*id) else {
            continue;
        };
        // An outdated picture with all characters is better than one with boxes.
        if field.has_drawn_text && !form.unwritable(*id, &field.shown(&field.value)).is_empty() {
            writer.has_boxes = true;
            continue;
        }
        writer.draw(field, &field.value, false)?;
    }
    for field in filling.hidden.iter().filter_map(|id| form.field(*id)) {
        writer.hide(field)?;
    }
    let has_values = !filling.values.is_empty();
    if has_values && form.has_xfa {
        writer.filled.form.insert(XFA, None);
    }
    // All pictures are right now, and programs that draw their own would show something else. But if
    // there are boxes in them, others may have the fonts for it.
    let is_drawn = filling.draws_fields && !writer.has_boxes;
    if form.needs_pictures && is_drawn && (has_values || !undrawn.is_empty()) {
        writer.filled.form.insert(NEED_APPEARANCES, None);
    }
    Ok(writer.filled)
}

/// Makes sure that a field can get a value. Characters that no font has are no reason against it: the
/// value has them, and the picture shows that there is something.
pub fn check(field: &Field, value: &FieldValue) -> Result<(), EditError> {
    let problem = if !field.is_open() {
        "a value into a field that is locked"
    } else if !field.fits(value) {
        "a value that does not fit its field"
    } else if let FieldValue::Text(text) = value {
        let most = match field.kind {
            FieldKind::Text {
                max_len: Some(most),
                ..
            } => most as usize,
            _ => super::MAX_FIELD_TEXT,
        };
        if text.chars().count() > most && !field.is_left_over(text) {
            "more text than a field can have"
        } else {
            return Ok(());
        }
    } else {
        return Ok(());
    };
    Err(EditError::InvalidChanges(problem))
}

struct Writer<'a, 'f, New> {
    pdf: &'a Pdf,
    form: &'f Form,
    pages: &'f HashSet<u32>,
    new: New,
    filled: Filled<'a>,
    /// Standard fonts that have been added to the file, by their places in the form.
    fonts: HashMap<usize, Reference>,
    /// Whether some picture has boxes in place of characters that no font has.
    has_boxes: bool,
}

impl<'a, New: FnMut() -> Result<Reference, EditError>> Writer<'a, '_, New> {
    fn dict(&self, id: ObjectIdentifier) -> Option<Dict<'a>> {
        match self.pdf.xref().get::<Object<'_>>(id)? {
            Object::Dict(dict) => Some(dict),
            _ => None,
        }
    }

    fn is_there(&self, field: &Field) -> bool {
        let mut pages = field.widgets.iter().map(|widget| widget.page);
        pages.any(|page| self.pages.contains(&page))
    }

    fn entries(&mut self, id: ObjectIdentifier) -> &mut Entries<'a> {
        &mut self.filled.changed.entry(id).or_default().entries
    }

    /// Gives a field another value, which goes into all objects that stand for it.
    fn fill(&mut self, field: &Field, value: &FieldValue) -> Result<(), EditError> {
        let old = self.old(field);
        let entries = || value_entries(field, value);
        for node in &field.nodes {
            self.entries(node.id).extend(entries());
            self.forget(node.id, &old, false);
            for above in &node.above {
                self.forget(*above, &old, true);
            }
            self.list(node);
        }
        for widget in &field.widgets {
            let nodes = field.nodes.iter().map(|node| node.id);
            let is_node = |id: ObjectIdentifier| nodes.clone().any(|node| node == id);
            // Values belong to the field, but some files have them everywhere.
            let others = widget.id.iter().chain(&widget.between);
            for id in others.copied().filter(|id| !is_node(*id)) {
                let dict = self.dict(id);
                let has = |key: &&[u8]| dict.as_ref().is_some_and(|dict| dict.contains_key(key));
                let gone = [V, RV, I].into_iter().filter(has).map(|key| (key, None));
                let gone: Vec<_> = gone.collect();
                self.entries(id).extend(gone);
                self.forget(id, &old, false);
            }
            self.filled.refilled.extend(widget.id);
        }
        self.draw(field, value, true)?;
        if !old.are_states {
            self.filled.overwritten.extend(old.texts);
        }
        Ok(())
    }

    /// Returns everything that the file says in a field, also if the field cannot have such a value
    /// and Blatt makes nothing of it.
    fn old(&self, field: &Field) -> Old {
        let nodes = field.nodes.iter();
        let nodes = nodes.flat_map(|node| node.above.iter().chain([&node.id]));
        let widgets = field.widgets.iter();
        let between = widgets.clone().flat_map(|widget| &widget.between);
        let dicts = nodes.chain(between).filter_map(|id| self.dict(*id));
        let dicts = dicts.chain(widgets.filter_map(|widget| self.widget_dict(widget)));
        let values = dicts.filter_map(|dict| dict.get::<Object<'_>>(V));
        let mut found: Vec<String> = values.flat_map(|value| texts(&value)).collect();
        found.push(field.shown(&field.value).to_string());
        if let FieldValue::Options { chosen, .. } = &field.value {
            // An option has a value and a label, and both can be somewhere.
            let options = field.kind.options();
            let is_old = |(nth, option): &(usize, &Choice)| {
                let is_named = |text: &String| **text == *option.value || **text == *option.label;
                chosen.contains(&(*nth as u32)) || found.iter().any(is_named)
            };
            let old = options.iter().enumerate().filter(is_old);
            let old = old.flat_map(|(_, option)| [&option.value, &option.label]);
            let old: Vec<String> = old.map(|text| text.to_string()).collect();
            found.extend(old);
        }
        let are_states = matches!(field.value, FieldValue::Button(_));
        // That is what all buttons have that are switched off.
        found.retain(|text| !text.trim().is_empty() && !(are_states && text == "Off"));
        found.sort_unstable();
        found.dedup();
        Old {
            texts: found,
            are_states,
        }
    }

    /// Takes away what else an object of a field can say about its old value.
    fn forget(&mut self, id: ObjectIdentifier, old: &Old, is_above: bool) {
        let Some(dict) = self.dict(id) else { return };
        let traces = old.traces_in(&dict, is_above);
        let change = self.filled.changed.entry(id).or_default();
        change.entries.extend(traces.entries);
        change.private.extend(traces.private);
    }

    /// Notes that the form has to list a field, if it does not do so.
    fn list(&mut self, node: &Node) {
        if node.is_loose {
            let top = node.above.last().copied().unwrap_or(node.id);
            self.filled.loose.insert(top);
        }
    }

    /// Takes values away from nodes that have several fields below them, and gives them to those of
    /// the fields that keep them.
    fn hand_down(&mut self, values: &BTreeMap<FieldId, FieldValue>) {
        let changed = values.keys().filter_map(|id| self.form.field(*id));
        let above: BTreeSet<ObjectIdentifier> = changed
            .flat_map(|field| &field.nodes)
            .flat_map(|node| node.above.iter().copied())
            .collect();
        for id in above {
            let says = |dict: &Dict<'_>| [V, RV, I].iter().any(|key| dict.contains_key(key));
            let Some(dict) = self.dict(id).filter(says) else {
                continue;
            };
            let others = self.form.fields.iter().zip(0..);
            let others = others.filter(|(_, other)| !values.contains_key(other));
            let heirs: Vec<ObjectIdentifier> = others
                .flat_map(|(field, _)| &field.nodes)
                .filter(|node| {
                    let way = node.above.iter().take_while(|above| **above != id);
                    let mut way = way.chain([&node.id]);
                    node.above.contains(&id)
                        && !way.any(|id| self.dict(*id).is_some_and(|dict| dict.contains_key(V)))
                })
                .map(|node| node.id)
                .collect();
            for heir in heirs {
                let inherited = [V, RV, I].into_iter();
                let inherited =
                    inherited.filter_map(|key| Some((key, Some(Value::Old(raw(&dict, key)?)))));
                let inherited: Vec<_> = inherited.collect();
                self.entries(heir).extend(inherited);
            }
            self.entries(id).extend([V, RV, I].map(|key| (key, None)));
        }
    }

    /// Draws all widgets of a field as they are with a `value`.
    fn draw(&mut self, field: &Field, value: &FieldValue, is_new: bool) -> Result<(), EditError> {
        for node in &field.nodes {
            // The PDF reader of Windows only looks for that in the field and right above its widgets,
            // and shows nothing if it is farther up.
            let has_own = self.dict(node.id).is_none_or(|dict| dict.contains_key(FT));
            if !has_own && let Some(kind) = kind_name(&field.kind) {
                let kind = Value::Name(kind.to_vec());
                self.entries(node.id).insert(FT, Some(kind));
            }
        }
        let widgets = field.widgets.iter().enumerate();
        for (nth, widget) in widgets.filter(|(_, w)| self.pages.contains(&w.page)) {
            let dict = self.widget_dict(widget);
            let Some(dict) = dict else { continue };
            let mut entries = Entries::new();
            match field.kind {
                FieldKind::CheckBox | FieldKind::Radio { .. } => {
                    let is_on = field.is_on(nth, value);
                    let state = if is_on { &widget.state[..] } else { b"Off" };
                    entries.insert(AS, Some(Value::Name(state.to_vec())));
                    if let Some(pictures) = self.states(field, nth, &dict)? {
                        entries.insert(AP, Some(pictures));
                    }
                }
                FieldKind::Signature => continue,
                _ => {
                    let Some(drawing) = self.form.drawing(field, nth, value, [0.0; 2]) else {
                        continue;
                    };
                    self.has_boxes |= drawing.has_boxes;
                    let picture = self.add_picture(&widget.style, drawing)?;
                    // Other ones, for when the mouse is on it, can have the old text.
                    let pictures = Value::Dict(vec![(N.to_vec(), Value::New(picture))]);
                    entries.insert(AP, Some(pictures));
                }
            }
            self.change_widget(field, widget, entries, is_new, value)?;
        }
        Ok(())
    }

    fn widget_dict(&self, widget: &Widget) -> Option<Dict<'a>> {
        match widget.id {
            Some(id) => self.dict(id),
            None => {
                let page = self.pdf.pages().get(widget.page as usize)?;
                let mut list = super::tree::widgets_on(page).into_iter();
                list.find(|(index, _)| *index == widget.index)?.1.dict
            }
        }
    }

    /// Changes the entries of a widget. One that is no object of its own becomes one, and then it is
    /// a field as well.
    fn change_widget(
        &mut self,
        field: &Field,
        widget: &Widget,
        entries: Entries<'a>,
        is_new: bool,
        value: &FieldValue,
    ) -> Result<(), EditError> {
        if let Some(id) = widget.id {
            self.entries(id).extend(entries);
            return Ok(());
        }
        let Some(dict) = self.widget_dict(widget) else {
            return Ok(());
        };
        let mut change = Change::default();
        if is_new {
            change = self.old(field).traces_in(&dict, false);
            change.entries.extend(value_entries(field, value));
        }
        change.entries.extend(entries);
        let place = (widget.page as usize, widget.index);
        let reference = (self.new)()?;
        let whole = Value::with(&dict, Entries::new());
        self.filled.added.push((reference, change.apply(whole)));
        self.filled.moved.insert(place, reference);
        self.filled.new_fields.push(reference);
        Ok(())
    }

    /// Returns the pictures of a button for its states, or `None` if the file has all of them.
    fn states(
        &mut self,
        field: &Field,
        nth: usize,
        widget: &Dict<'a>,
    ) -> Result<Option<Value<'a>>, EditError> {
        let Widget { state, style, .. } = &field.widgets[nth];
        let old = picture(widget);
        let has = |name: &[u8]| match &old {
            Picture::States(states) => states.contains_key(name),
            _ => false,
        };
        if has(state) {
            return Ok(None);
        }
        let mut pictures: Vec<(Vec<u8>, Value<'a>)> = match &old {
            Picture::States(states) => states
                .entries()
                .map(|(name, picture)| (name.as_ref().to_vec(), Value::Old(picture)))
                .collect(),
            _ => Vec::new(),
        };
        let is_new = pictures.is_empty();
        for (name, value) in [
            (&state[..], FieldValue::Button(Some(nth as u32))),
            (b"Off", FieldValue::Button(None)),
        ] {
            if (is_new || name == state)
                && let Some(drawing) = self.form.drawing(field, nth, &value, [0.0; 2])
            {
                let picture = self.add_picture(style, drawing)?;
                pictures.push((name.to_vec(), Value::New(picture)));
            }
        }
        Ok(Some(Value::Dict(vec![(N.to_vec(), Value::Dict(pictures))])))
    }

    fn add_picture(&mut self, style: &Style, drawing: Drawing) -> Result<Reference, EditError> {
        let mut fonts = Vec::new();
        for (nth, font) in drawing.fonts {
            let font = self.font(font)?;
            fonts.push((format!("F{nth}").into_bytes(), font));
        }
        let picture = (self.new)()?;
        let entries = Box::new(picture_entries(style, fonts));
        let data = drawing.content;
        self.filled
            .added
            .push((picture, Value::Stream { entries, data }));
        Ok(picture)
    }

    /// Returns what stands for a font of the form in the new file.
    fn font(&mut self, font: usize) -> Result<Value<'a>, EditError> {
        let face = &self.form.faces[font];
        if let Some(dict) = face.dictionary() {
            if let Some(known) = self.fonts.get(&font) {
                return Ok(Value::New(*known));
            }
            let reference = (self.new)()?;
            self.fonts.insert(font, reference);
            self.filled.added.push((reference, dict));
            return Ok(Value::New(reference));
        }
        Ok(font_in_file(self.pdf, &face.source).unwrap_or(Value::Name(b"None".to_vec())))
    }

    fn hide(&mut self, field: &Field) -> Result<(), EditError> {
        let pages = self.pages;
        for widget in field.widgets.iter().filter(|w| pages.contains(&w.page)) {
            let flags = self.widget_dict(widget).and_then(|dict| dict.get::<u32>(F));
            let flags = i64::from(flags.unwrap_or(0)) | HIDDEN;
            let entries = Entries::from([(F, Some(Value::Integer(flags)))]);
            self.change_widget(field, widget, entries, false, &field.value)?;
        }
        Ok(())
    }
}

/// Returns what a PDF calls this kind of field.
fn kind_name(kind: &FieldKind) -> Option<&'static [u8]> {
    Some(match kind {
        FieldKind::Text { .. } => TX,
        FieldKind::CheckBox | FieldKind::Radio { .. } | FieldKind::PushButton => BTN,
        FieldKind::Combo { .. } | FieldKind::List { .. } => CH,
        FieldKind::Signature => return None,
    })
}

/// Returns the entries of a field with this value.
fn value_entries<'a>(field: &Field, value: &FieldValue) -> Entries<'a> {
    let text = |text: &str| Value::String(encode_text(&text.replace('\n', "\r")));
    let options = field.kind.options();
    let mut entries = Entries::from([(V, None), (RV, None)]);
    match value {
        // The standard wants nobody to save a password.
        FieldValue::Text(_)
            if matches!(
                field.kind,
                FieldKind::Text {
                    is_password: true,
                    ..
                }
            ) => {}
        FieldValue::Text(words) => {
            entries.insert(V, (!words.is_empty()).then(|| text(words)));
            if !options.is_empty() {
                entries.insert(I, None);
            }
        }
        FieldValue::Button(on) => {
            let on = on.and_then(|on| field.widgets.get(on as usize));
            let state = on.map_or(b"Off".to_vec(), |widget| widget.state.clone());
            entries.insert(V, Some(Value::Name(state)));
        }
        FieldValue::Options { chosen, top } => {
            let chosen_options = chosen.iter().filter_map(|i| options.get(*i as usize));
            let mut values: Vec<_> = chosen_options.map(|option| text(&option.value)).collect();
            let value = match values.len() {
                0 | 1 => values.pop(),
                _ => Some(Value::Array(values)),
            };
            entries.insert(V, value);
            let indices = chosen.iter().map(|i| Value::Integer(i64::from(*i)));
            let indices = Value::Array(indices.collect());
            entries.insert(I, (!chosen.is_empty()).then_some(indices));
            if matches!(field.kind, FieldKind::List { .. }) {
                let top = (*top > 0).then(|| Value::Integer(i64::from(*top)));
                entries.insert(TI, top);
            }
        }
    }
    entries
}

/// Describes the stream with a picture of a widget that writes with these fonts.
pub fn picture_entries<'a>(style: &Style, fonts: Vec<(Vec<u8>, Value<'a>)>) -> Value<'a> {
    let name = |name: &[u8]| Value::Name(name.to_vec());
    let numbers = |numbers: &[f32]| {
        let numbers = numbers
            .iter()
            .map(|number| Value::Decimal(f64::from(*number)));
        Value::Array(numbers.collect())
    };
    let mut resources = Vec::new();
    if !fonts.is_empty() {
        resources.push((FONT.to_vec(), Value::Dict(fonts)));
    }
    let mut entries = vec![
        (b"Type".to_vec(), name(b"XObject")),
        (b"Subtype".to_vec(), name(b"Form")),
        (b"Resources".to_vec(), Value::Dict(resources)),
        (
            b"BBox".to_vec(),
            numbers(&[0.0, 0.0, style.width, style.height]),
        ),
    ];
    if let Some(matrix) = style.matrix() {
        entries.push((b"Matrix".to_vec(), numbers(&matrix)));
    }
    Value::Dict(entries)
}

/// Returns a font as the opened file has it.
pub fn font_in_file<'a>(pdf: &'a Pdf, source: &Source) -> Option<Value<'a>> {
    match source {
        Source::Object(id) => Some(Value::Reference(*id)),
        Source::Named(name) => {
            let catalog = pdf.xref().get::<Dict<'_>>(pdf.xref().root_id())?;
            let form = catalog.get::<Dict<'_>>(ACRO_FORM)?;
            let fonts = form.get::<Dict<'_>>(DR)?.get::<Dict<'_>>(FONT)?;
            raw(&fonts, name).map(Value::Old)
        }
        Source::InPicture(picture, name) => {
            let picture = pdf.xref().get::<Stream<'_>>(*picture)?;
            let resources = picture.dict().get::<Dict<'_>>(RESOURCES)?;
            raw(&resources.get::<Dict<'_>>(FONT)?, name).map(Value::Old)
        }
        Source::Standard(_) => None,
    }
}

impl<'a> Filled<'a> {
    /// Returns whether the form itself has to change.
    pub fn changes_form(&self) -> bool {
        !(self.form.is_empty() && self.loose.is_empty() && self.new_fields.is_empty())
    }

    /// Returns the entries of the catalog that change with the form.
    pub fn of_catalog(&self) -> Entries<'a> {
        // It asks for the description of the form that is about to go.
        let has_lost_xfa = self.form.contains_key(XFA);
        let entry = has_lost_xfa.then_some((NEEDS_RENDERING, None));
        entry.into_iter().collect()
    }

    /// Returns what becomes of the form itself. `now` is how it would be written otherwise, and `old`
    /// how the opened file has it.
    pub fn form(&mut self, mut now: Value<'a>, old: &Dict<'a>) -> Value<'a> {
        let mut entries = std::mem::take(&mut self.form);
        let loose = std::mem::take(&mut self.loose)
            .into_iter()
            .map(Value::Reference);
        let new = std::mem::take(&mut self.new_fields)
            .into_iter()
            .map(Value::New);
        let mut more = loose.chain(new).peekable();
        if more.peek().is_some() {
            let mut fields = match now.take(FIELDS) {
                // Some of them have just gone with their pages.
                Some(Value::Array(left)) => left,
                _ => {
                    let fields = old.get::<Array<'_>>(FIELDS);
                    let fields = fields.iter().flat_map(Array::raw_iter);
                    fields.map(Value::Old).collect()
                }
            };
            fields.extend(more);
            entries.insert(FIELDS, Some(Value::Array(fields)));
        }
        now.amended(entries)
    }
}
