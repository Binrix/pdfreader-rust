//! The form of a file: its fields, what is in them, and where they are on the pages.
//!
//! The fields hang in a tree below the catalog, and take much of what they are from the nodes above
//! them. What can be seen of a field are its widgets, which are annotations of the pages. Some
//! fields have several of them, and some files have widgets that are missing in the tree.
//!
//! [`Form`] has nothing that belongs to the opened file, so that every thread can have it. How a
//! value is written into the file is in [`write`], and what it looks like in [`draw`].

mod draw;
mod face;
mod layout;
mod sheet;
mod style;
mod tree;
mod write;

use std::collections::HashMap;
use std::fmt;
use std::sync::Arc;

use hayro_syntax::Pdf;
use hayro_syntax::object::ObjectIdentifier;

use crate::changes::Quad;
pub use draw::Rows;
use face::Face;
pub use layout::Layout;
pub use sheet::Sheet;
pub use style::Style;
pub use tree::read;
pub use write::{Filled, Filling, fill, loses_values};

/// The place of a field in [`Form::fields`], by which it is known as long as the file is open.
pub type FieldId = u32;

/// Longest text that a field can have in Blatt, in characters.
pub const MAX_FIELD_TEXT: usize = 20_000;

/// What is in a field.
#[derive(Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum FieldValue {
    /// What somebody has written, with `\n` at the end of lines; empty if that is nothing.
    Text(Arc<str>),
    /// Which one of the [widgets](Field::widgets) is switched on, if any. If several are switched on
    /// together, it is the first of them.
    Button(Option<u32>),
    /// Which of the options are selected.
    Options {
        /// Their places in ascending order.
        chosen: Arc<[u32]>,
        /// The uppermost one that can be seen in a list.
        top: u32,
    },
}

impl fmt::Debug for FieldValue {
    /// Says nothing about what people have written, because messages can end up anywhere.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Text(text) => write!(f, "Text({} bytes)", text.len()),
            Self::Button(button) => write!(f, "Button({button:?})"),
            Self::Options { chosen, top } => write!(f, "Options({chosen:?} from {top})"),
        }
    }
}

impl FieldValue {
    /// Creates the value of a field with this text.
    pub fn text(text: impl Into<Arc<str>>) -> Self {
        Self::Text(text.into())
    }

    /// Selects one option, or none.
    pub fn option(chosen: Option<u32>) -> Self {
        Self::Options {
            chosen: chosen.into_iter().collect(),
            top: 0,
        }
    }

    /// Returns whether nothing is filled in.
    pub fn is_empty(&self) -> bool {
        match self {
            Self::Text(text) => text.is_empty(),
            Self::Button(button) => button.is_none(),
            Self::Options { chosen, .. } => chosen.is_empty(),
        }
    }

    /// Returns whether both mean the same, wherever a list has been scrolled to.
    pub fn is_same(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::Options { chosen: a, .. }, Self::Options { chosen: b, .. }) => a == b,
            _ => self == other,
        }
    }
}

/// One of the options of a field to choose from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Choice {
    /// What the file notes as the value of the field.
    pub value: Arc<str>,
    /// What people read.
    pub label: Arc<str>,
}

/// What can be done with a field.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum FieldKind {
    Text {
        is_multiline: bool,
        /// What is written must not be readable, and is never saved.
        is_password: bool,
        /// Most characters that fit in.
        max_len: Option<u32>,
        /// Whether each character has a cell of its own, of which there are `max_len`.
        is_comb: bool,
        /// Whether more can be written than there is room for.
        scrolls: bool,
    },
    /// A box to tick. With several widgets that stand for different things, only one of them can be
    /// ticked.
    CheckBox,
    /// Of these buttons, only one is switched on at a time.
    Radio {
        /// Whether a click on the one that is switched on switches it off.
        can_be_empty: bool,
    },
    /// Shows one of its options, and the others when asked for.
    Combo {
        options: Arc<[Choice]>,
        /// Whether people can write something else as well.
        is_editable: bool,
    },
    /// Shows all of its options at once.
    List {
        options: Arc<[Choice]>,
        is_multiple: bool,
    },
    /// A button that starts a script or sends the form, neither of which Blatt does.
    PushButton,
    Signature,
}

impl FieldKind {
    /// Returns whether it is something that people fill in here.
    pub fn is_fillable(&self) -> bool {
        !matches!(self, Self::PushButton | Self::Signature)
    }

    /// Returns the options to choose from, if it has any.
    pub fn options(&self) -> &[Choice] {
        match self {
            Self::Combo { options, .. } | Self::List { options, .. } => options,
            _ => &[],
        }
    }

    /// Returns whether people write into it.
    pub fn is_written(&self) -> bool {
        matches!(
            self,
            Self::Text { .. }
                | Self::Combo {
                    is_editable: true,
                    ..
                }
        )
    }
}

/// A field of a form. Those with the same name are one.
#[derive(Debug, Clone)]
pub struct Field {
    /// With the names of all nodes above it; empty if the file does not say.
    pub name: Arc<str>,
    /// What people call it; its own name if the file does not say.
    pub label: Arc<str>,
    pub kind: FieldKind,
    /// What is in it in the opened file.
    pub value: FieldValue,
    /// Whether the file asks not to change it.
    pub is_locked: bool,
    pub is_required: bool,
    /// Where it can be seen, and how it is switched on.
    pub widgets: Vec<Widget>,
    /// Whether its buttons with the same state are switched on together.
    pub(crate) is_in_unison: bool,
    /// Whether its value in the file, or a picture of it, would be lost with another one.
    pub(crate) had_value: bool,
    /// Whether the file does not have a picture for what is in it, or only an outdated one.
    pub(crate) is_undrawn: bool,
    /// Whether a picture of it in the file shows any text.
    pub(crate) has_drawn_text: bool,
    /// Places in the form of the fonts that its pictures in the file are written with. They have the
    /// characters of its text, which those of the form itself need not have.
    pub(crate) spare: Vec<usize>,
    /// The objects that the tree has for it: more than one if several have the same name.
    pub(crate) nodes: Vec<Node>,
}

/// An object that is a field, and where it is in the tree.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Node {
    pub id: ObjectIdentifier,
    /// Those above it, the closest one first.
    pub above: Vec<ObjectIdentifier>,
    /// Whether the form does not list it.
    pub is_loose: bool,
}

/// A place where a field can be seen.
#[derive(Debug, Clone)]
pub struct Widget {
    /// Zero-based index of its page in the opened file.
    pub page: u32,
    /// Its place in the list of annotations of that page.
    pub index: usize,
    /// Where that is, as the opened file shows its page.
    pub area: Quad,
    /// Whether it can be seen.
    pub is_shown: bool,
    /// What a button stands for; empty for all others.
    pub label: Arc<str>,
    pub style: Arc<Style>,
    /// What a button is called when it is switched on.
    pub(crate) state: Vec<u8>,
    /// The object that it is, and those between it and its field, which are none as a rule.
    pub(crate) id: Option<ObjectIdentifier>,
    pub(crate) between: Vec<ObjectIdentifier>,
}

impl Field {
    /// Returns whether somebody can fill it in who is allowed to.
    pub fn is_open(&self) -> bool {
        !self.is_locked && self.kind.is_fillable()
    }

    /// Returns whether the opened file shows nothing at all of the field, neither something in it nor
    /// a border.
    pub fn is_blank(&self) -> bool {
        let is_plain = |widget: &Widget| {
            let style = &widget.style;
            style.background.is_empty() && style.border.is_empty()
        };
        !self.had_value && self.value.is_empty() && self.widgets.iter().all(is_plain)
    }

    /// Returns whether a widget is switched on if the field has this value.
    pub fn is_on(&self, widget: usize, value: &FieldValue) -> bool {
        let FieldValue::Button(Some(on)) = value else {
            return false;
        };
        let on = *on as usize;
        let state = |widget: usize| self.widgets.get(widget).map(|widget| &widget.state);
        widget == on || self.is_in_unison && state(widget).is_some() && state(widget) == state(on)
    }

    /// Returns the value of the field with this widget switched on.
    pub fn switched_on(&self, widget: usize) -> FieldValue {
        let all = 0..self.widgets.len();
        let on = FieldValue::Button(Some(widget as u32));
        // The first one of those that are on together stands for all of them.
        let first = all.into_iter().find(|other| self.is_on(*other, &on));
        FieldValue::Button(first.map(|first| first as u32))
    }

    /// Returns what the field has after a click on one of its buttons.
    pub fn clicked(&self, widget: usize, value: &FieldValue) -> FieldValue {
        let is_on = self.is_on(widget, value);
        match self.kind {
            FieldKind::Radio {
                can_be_empty: false,
            } if is_on => value.clone(),
            _ if is_on => FieldValue::Button(None),
            _ => self.switched_on(widget),
        }
    }

    /// Returns the text that a value shows in a field of one line, and what people read of it.
    pub fn shown(&self, value: &FieldValue) -> Arc<str> {
        match value {
            FieldValue::Text(text) => Arc::clone(text),
            FieldValue::Options { chosen, .. } => {
                let options = self.kind.options();
                let labels = chosen.iter().filter_map(|i| options.get(*i as usize));
                let labels: Vec<&str> = labels.map(|option| &*option.label).collect();
                labels.join(", ").into()
            }
            FieldValue::Button(on) => on
                .and_then(|on| self.widgets.get(on as usize))
                .map_or_else(Arc::default, |widget| Arc::clone(&widget.label)),
        }
    }

    /// Returns the places in the form of the fonts that a widget of this style is written with.
    fn fonts(&self, style: &Style) -> impl Iterator<Item = usize> {
        let usual = [style.font, style.fallback].into_iter();
        usual.chain(self.spare.iter().copied())
    }

    /// Returns whether a text is the one that the file has in the field, or what is left of it after
    /// deleting some characters. That can always be there, also if it is too long for the field or the
    /// fonts do not have all of it.
    pub fn is_left_over(&self, text: &str) -> bool {
        let old = self.shown(&self.value);
        let mut old = old.chars();
        text.chars().all(|c| old.any(|other| other == c))
    }

    /// Returns whether the field can have such a value.
    pub fn fits(&self, value: &FieldValue) -> bool {
        let count = self.kind.options().len();
        match (&self.kind, value) {
            (FieldKind::Text { .. }, FieldValue::Text(_)) => true,
            (
                FieldKind::Combo {
                    is_editable: true, ..
                },
                FieldValue::Text(_),
            ) => true,
            (FieldKind::CheckBox | FieldKind::Radio { .. }, FieldValue::Button(on)) => {
                on.is_none_or(|on| (on as usize) < self.widgets.len())
            }
            (FieldKind::Combo { .. }, FieldValue::Options { chosen, .. }) => {
                chosen.len() <= 1 && chosen.iter().all(|i| (*i as usize) < count)
            }
            (FieldKind::List { is_multiple, .. }, FieldValue::Options { chosen, .. }) => {
                (*is_multiple || chosen.len() <= 1)
                    && chosen.iter().all(|i| (*i as usize) < count)
                    && chosen.is_sorted_by(|a, b| a < b)
            }
            _ => false,
        }
    }
}

/// The form of a file. One without any fields is empty.
#[derive(Debug, Clone, Default)]
pub struct Form {
    pub fields: Vec<Field>,
    /// Whether there is a second description of the form for programs of Adobe. It goes as soon as
    /// somebody fills something in, because it would still show the old values.
    pub has_xfa: bool,
    /// Whether scripts of the form would work out some of its fields.
    pub calculates: bool,
    /// The fields on each page and which of their widgets is there, in the order in which the Tab key
    /// goes through them.
    pub(crate) order: HashMap<u32, Vec<(FieldId, u32)>>,
    /// Whether programs are to draw all fields anew.
    pub(crate) needs_pictures: bool,
    /// The fonts that fields are written with, by [`Style::font`]. Without them, nothing can be
    /// drawn.
    pub(crate) faces: Vec<Face>,
}

impl Form {
    /// Returns a field.
    pub fn field(&self, id: FieldId) -> Option<&Field> {
        self.fields.get(id as usize)
    }

    /// Returns whether the form is only there for programs of Adobe, and has nothing to fill in here.
    pub fn is_only_xfa(&self) -> bool {
        self.has_xfa && !self.fields.iter().any(|field| field.kind.is_fillable())
    }

    /// Returns whether somebody can fill in anything.
    pub fn is_fillable(&self) -> bool {
        let is_there = |field: &Field| field.widgets.iter().any(|widget| widget.is_shown);
        self.fields
            .iter()
            .any(|field| field.is_open() && is_there(field))
    }

    /// Returns the fields that can be seen on a page of the opened file and which of their widgets is
    /// there, in the order in which the Tab key goes through them.
    pub fn on_page(&self, page: u32) -> &[(FieldId, u32)] {
        self.order.get(&page).map_or(&[], Vec::as_slice)
    }

    /// Returns the pages of the opened file on which the field is, in ascending order.
    pub fn pages_of(&self, id: FieldId) -> Vec<u32> {
        let widgets = self.field(id).map_or(&[][..], |field| &field.widgets);
        let mut pages: Vec<u32> = widgets.iter().map(|widget| widget.page).collect();
        pages.sort_unstable();
        pages.dedup();
        pages
    }

    /// Returns the fields of which the file has no picture, or an outdated one. Blatt draws them
    /// itself if [asked to](crate::Changes::draws_fields).
    pub fn undrawn(&self) -> impl Iterator<Item = FieldId> {
        let fields = self.fields.iter().zip(0..);
        fields
            .filter(|(field, _)| field.is_undrawn)
            .map(|(_, id)| id)
    }

    /// Returns the fonts of a field as its style has them, the preferred one first.
    fn faces(&self, field: &Field, style: &Style) -> Vec<&Face> {
        let fonts = field.fonts(style);
        fonts.map(|font| &self.faces[font]).collect()
    }

    /// Returns the characters of `text` that no font of this field has, each of them once. Pictures
    /// have a box in place of each.
    pub fn unwritable(&self, id: FieldId, text: &str) -> Vec<char> {
        let Some(field) = self.field(id).filter(|_| self.has_faces()) else {
            return Vec::new();
        };
        let mut missing = Vec::new();
        for widget in &field.widgets {
            let faces = self.faces(field, &widget.style);
            for c in text.chars() {
                let is_space = matches!(c, '\n' | '\t' | ' ');
                if !is_space && !faces.iter().any(|face| face.has(c)) && !missing.contains(&c) {
                    missing.push(c);
                }
            }
        }
        missing
    }

    /// Returns whether a field of the file can get this value. Everything can that somebody writes who
    /// heeds [`MAX_FIELD_TEXT`] and the length that the field is for, and that deletes some of a
    /// longer text.
    pub fn accepts(&self, id: FieldId, value: &FieldValue) -> bool {
        let field = self.field(id);
        field.is_some_and(|field| write::check(field, value).is_ok())
    }

    /// Returns whether everything is there to draw fields.
    pub fn has_faces(&self) -> bool {
        !self.faces.is_empty()
    }

    /// Arranges `text` in a widget of a field, the same way as in the file.
    pub fn layout(&self, id: FieldId, widget: usize, text: &str) -> Option<Layout> {
        let field = self.field(id).filter(|_| self.has_faces())?;
        let style = &field.widgets.get(widget)?.style;
        Some(Layout::new(field, style, &self.faces(field, style), text))
    }
}

/// Reads the form of a file, or returns an empty one if hayro panics on it. Without `faces`, it does
/// not read the fonts, which takes longer, and nothing can be drawn.
pub fn form(pdf: &Pdf, with_faces: bool) -> Form {
    let read = std::panic::AssertUnwindSafe(|| read(pdf, with_faces));
    std::panic::catch_unwind(read).unwrap_or_default()
}
