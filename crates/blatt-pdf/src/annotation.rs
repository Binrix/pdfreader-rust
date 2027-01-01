//! Turns annotations into objects.

use blatt_crypt::encode_text;
use hayro_syntax::object::dict::keys::{AP, AS, C, CONTENTS, M, POPUP, RC, RECT};
use hayro_syntax::object::{Dict, Rect as PageBox};
use hayro_syntax::page::{Page, Rotation};

use crate::changes::{Annotation, Edit, Quad};
use crate::traces::Entries;
use crate::value::Value;
use crate::write::{self, Reference};
use crate::{EditError, existing};

/// How far the box of a drawing reaches beyond what is drawn, in points. Cut off right at their
/// edges, areas would lose some of the pixels that they cover in part.
const MARGIN: f64 = 1.0;
/// Flags of an annotation: it is printed as well, and its picture keeps size and direction when the
/// page is enlarged or turned. Programs that go by the standard do the latter with all notes, and
/// others do not.
const PRINTED: i64 = 1 << 2;
const KEEPS_SIZE: i64 = 1 << 3;
const STAYS_UPRIGHT: i64 = 1 << 4;
/// The entries that the standard has for markings, notes and their windows.
const KNOWN: [&[u8]; 33] = [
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
    b"T",
    b"Popup",
    b"RC",
    b"CreationDate",
    b"IRT",
    b"Subj",
    b"RT",
    b"IT",
    b"Open",
    b"Name",
    b"State",
    b"StateModel",
    b"QuadPoints",
    b"Parent",
];

/// Four corners in the coordinates that the page itself uses, in the order of [`Quad`].
pub type Corners = [(f64, f64); 4];

/// What makes an annotation look the same in every reader.
pub struct Drawing {
    /// Left, bottom, right and top side.
    bounds: [f64; 4],
    /// Shares of red, green and blue.
    color: [f64; 3],
    /// Entries of the stream that draws it, and what draws it.
    pub appearance: Vec<u8>,
    pub content: Vec<u8>,
}

impl Drawing {
    /// Draws `annotation` on `page`, with `opacity` from 0 to 1. The page is turned by so many
    /// `quarter_turns` afterwards.
    ///
    /// # Errors
    ///
    /// Returns [`EditError::InvalidChanges`] if nothing can be seen of a part of it.
    pub fn new(
        annotation: &Annotation,
        opacity: f64,
        page: &Page<'_>,
        quarter_turns: u8,
    ) -> Result<Self, EditError> {
        let areas = match annotation {
            Annotation::Markup(markup) => &markup.areas[..],
            Annotation::Note(note) => &[note.area()],
        };
        if areas.is_empty() || !areas.iter().all(Quad::is_area) {
            return Err(EditError::InvalidChanges("an annotation without an area"));
        }
        let layers = annotation.layers(quarter_turns);
        // Whole documents can be marked, so each shape is worked out only once.
        let layers = layers.into_iter().map(|layer| {
            let shapes = layer.shapes.iter().map(|shape| to_page(page, shape));
            (shapes.collect(), layer.color, layer.is_tint)
        });
        let layers: Vec<(Vec<Corners>, _, _)> = layers.collect();
        let bounds = match annotation {
            Annotation::Markup(_) => {
                let shapes = layers.iter().flat_map(|(shapes, ..)| shapes);
                let corners: Vec<_> = shapes.copied().flatten().collect();
                let [left, bottom, right, top] = bounds(&corners);
                [left - MARGIN, bottom - MARGIN, right + MARGIN, top + MARGIN]
            }
            // It has free space at its sides, and has to be the same size however often it is drawn.
            Annotation::Note(note) => bounds(&to_page(page, &note.area())),
        };

        // Drawn straight onto the page and not as a group: hayro as published would multiply a
        // group with nothing, and other programs that use it would hide the text below.
        let mut state = Vec::new();
        if layers.iter().any(|(.., is_tint)| *is_tint) {
            state.extend(b"/BM/Multiply");
        }
        if opacity < 1.0 {
            state.extend(b"/ca");
            write::decimal(&mut state, opacity);
        }
        let mut appearance = b"/Type/XObject/Subtype/Form/Resources<<".to_vec();
        let mut content = Vec::new();
        if !state.is_empty() {
            appearance.extend(b"/ExtGState<</G<</Type/ExtGState");
            appearance.extend(state);
            appearance.extend(b">>>>");
            content.extend(b"/G gs");
        }
        appearance.extend(b">>/BBox[");
        for side in bounds {
            write::decimal(&mut appearance, side);
        }
        appearance.push(b']');
        for (shapes, color, _) in layers {
            for share in shares(color) {
                write::decimal(&mut content, share);
            }
            content.extend(b" rg");
            // All of them at once, so that nothing is colored twice where they overlap.
            for [top_left, top_right, bottom_left, bottom_right] in shapes {
                let corners = [top_left, top_right, bottom_right, bottom_left];
                for ((x, y), operator) in corners.into_iter().zip([" m", " l", " l", " l"]) {
                    write::decimal(&mut content, x);
                    write::decimal(&mut content, y);
                    content.extend(operator.as_bytes());
                }
                content.extend(b" h");
            }
            content.extend(b" f");
        }
        Ok(Self {
            bounds,
            color: shares(annotation.color()),
            appearance,
            content,
        })
    }

    /// Returns `annotation` as a new object on `page` that is drawn by the stream `appearance`.
    ///
    /// It says nothing about who has made it, and when.
    pub fn annotation(
        &self,
        annotation: &Annotation,
        page: &Page<'_>,
        page_reference: Reference,
        appearance: Reference,
    ) -> Value<'static> {
        let name = |name: &[u8]| Value::Name(name.to_vec());
        let mut entries = vec![
            (b"Type".to_vec(), name(b"Annot")),
            (b"Subtype".to_vec(), name(existing::name_of(annotation))),
        ];
        let flags = match annotation {
            Annotation::Markup(markup) => {
                // Top left, top right, bottom left, bottom right. The standard says it
                // differently, but all programs do it this way.
                let corners = markup.areas.iter().flat_map(|area| to_page(page, area));
                let corners = corners.flat_map(|(x, y)| [x, y]);
                entries.push((b"QuadPoints".to_vec(), numbers(corners)));
                PRINTED
            }
            Annotation::Note(_) => {
                // The sign of programs that draw one of their own.
                entries.push((b"Name".to_vec(), name(b"Note")));
                PRINTED | KEEPS_SIZE | STAYS_UPRIGHT
            }
        };
        entries.push((b"F".to_vec(), Value::Integer(flags)));
        entries.push((b"P".to_vec(), Value::New(page_reference)));
        if !annotation.text().is_empty() {
            entries.push((CONTENTS.to_vec(), words(annotation.text())));
        }
        let drawn = self.drawn_by(appearance).into_iter();
        entries.extend(drawn.map(|(key, value)| (key.to_vec(), value)));
        Value::Dict(entries)
    }

    fn drawn_by(&self, appearance: Reference) -> [(&'static [u8], Value<'static>); 3] {
        let normal = Value::Dict(vec![(b"N".to_vec(), Value::New(appearance))]);
        [
            // Readers fit the box of the drawing into this one.
            (RECT, numbers(self.bounds)),
            (C, numbers(self.color)),
            (AP, normal),
        ]
    }
}

/// An annotation of the opened file as it is to be.
pub struct Successor<'a> {
    dict: Dict<'a>,
    entries: Entries<'a>,
    /// Whether everything goes that no standard knows. Programs can keep a copy of the text there.
    is_reworded: bool,
    /// `None` if its picture stays, or if it needs none.
    pub drawing: Option<Drawing>,
}

impl<'a> Successor<'a> {
    /// Edits an annotation that is `old` until now. If it `has_own_window` that is not in the list
    /// of the page, that goes along with the old text. The page is turned by so many
    /// `quarter_turns`.
    ///
    /// # Errors
    ///
    /// Returns [`EditError::InvalidChanges`] if nothing could be seen of it afterwards.
    pub fn new(
        dict: &Dict<'a>,
        old: &Annotation,
        edit: &Edit,
        has_own_window: bool,
        page: &Page<'_>,
        quarter_turns: u8,
    ) -> Result<Self, EditError> {
        let new = old.edited(edit);
        let mut entries = Entries::new();
        if let Some(text) = &edit.text {
            entries.extend(without_words());
            if !text.is_empty() {
                entries.insert(CONTENTS, Some(words(text)));
            }
            if has_own_window {
                entries.insert(POPUP, None);
            }
        }
        // Nobody knows what another program has put into the picture, so it goes with the text.
        let is_redrawn = edit.color.is_some()
            || edit.text.is_some() && !old.text().is_empty()
            || !existing::is_drawn(dict);
        let opacity = existing::opacity(dict);
        let drawing = is_redrawn.then(|| Drawing::new(&new, opacity, page, quarter_turns));
        if let (None, Annotation::Note(note)) = (&drawing, &new)
            && edit.place.is_some()
        {
            if !note.area().is_area() {
                return Err(EditError::InvalidChanges("a note without an area"));
            }
            let area = to_page(page, &note.area());
            entries.insert(RECT, Some(numbers(bounds(&area))));
        }
        Ok(Self {
            dict: dict.clone(),
            entries,
            is_reworded: edit.text.is_some(),
            drawing: drawing.transpose()?,
        })
    }

    /// Does the same for the window of an annotation, which goes where that goes and must not
    /// repeat the old text. Returns `None` if it can stay as it is.
    pub fn window(dict: &Dict<'a>, old: &Annotation, edit: &Edit, page: &Page<'_>) -> Option<Self> {
        let mut entries = Entries::new();
        if edit.text.is_some() {
            entries.extend(without_words());
        }
        if let (Annotation::Note(note), Some(place)) = (old, edit.place)
            && let Some(PageBox { x0, y0, x1, y1 }) = dict.get::<PageBox>(RECT)
        {
            let corner = |[x, y]: [f32; 2]| to_page(page, &Quad([[x, y]; 4]))[0];
            let (from, to) = (corner(note.place), corner(place));
            let (right, up) = (to.0 - from.0, to.1 - from.1);
            let moved = [x0 + right, y0 + up, x1 + right, y1 + up];
            entries.insert(RECT, Some(numbers(moved)));
        }
        (!entries.is_empty()).then(|| Self {
            dict: dict.clone(),
            entries,
            is_reworded: edit.text.is_some(),
            drawing: None,
        })
    }

    /// Returns what to write. If there is a [`drawing`](Self::drawing), it goes into the stream
    /// `appearance`.
    pub fn into_value(self, appearance: Option<Reference>) -> (Value<'a>, Option<Drawing>) {
        let mut entries = self.entries;
        if let Some((drawing, appearance)) = self.drawing.as_ref().zip(appearance) {
            let drawn = drawing.drawn_by(appearance).into_iter();
            entries.extend(drawn.map(|(key, value)| (key, Some(value))));
            // Which one of several appearances to take.
            entries.insert(AS, None);
        }
        let mut value = Value::with(&self.dict, entries);
        if let (true, Value::Dict(entries)) = (self.is_reworded, &mut value) {
            entries.retain(|(key, _)| KNOWN.contains(&key.as_slice()));
        }
        (value, self.drawing)
    }
}

/// Returns the entries of an annotation that go with its old text. The time of the last change is
/// not true any more, and nobody writes down the new one.
fn without_words<'a>() -> Entries<'a> {
    [CONTENTS, RC, M].map(|key| (key, None)).into()
}

fn words(text: &str) -> Value<'static> {
    // That is how the standard and Acrobat end the lines of an annotation.
    Value::String(encode_text(&text.replace('\n', "\r")))
}

fn shares(color: [u8; 3]) -> [f64; 3] {
    color.map(|share| f64::from(share) / 255.0)
}

fn numbers(numbers: impl IntoIterator<Item = f64>) -> Value<'static> {
    Value::Array(numbers.into_iter().map(Value::Decimal).collect())
}

/// Returns the left, bottom, right and top side of what contains all `points`.
fn bounds(points: &[(f64, f64)]) -> [f64; 4] {
    let start = [f64::MAX, f64::MAX, f64::MIN, f64::MIN];
    points.iter().fold(start, |[x0, y0, x1, y1], (x, y)| {
        [x0.min(*x), y0.min(*y), x1.max(*x), y1.max(*y)]
    })
}

/// Turns corners from the top-left corner of the page as it is shown into the coordinates that the
/// page itself uses.
fn to_page(page: &Page<'_>, quad: &Quad) -> Corners {
    let PageBox { x0, y0, .. } = page.intersected_crop_box();
    let (width, height) = page.base_dimensions();
    let (width, height) = (f64::from(width), f64::from(height));
    quad.0.map(|corner| {
        let [x, y] = corner.map(f64::from);
        // From the top-left corner before the rotation.
        let (right, down) = match page.rotation() {
            Rotation::None => (x, y),
            Rotation::Horizontal => (y, height - x),
            Rotation::Flipped => (width - x, height - y),
            Rotation::FlippedHorizontal => (width - y, x),
        };
        (x0 + right, y0 + height - down)
    })
}

/// Does the opposite of [`to_page`].
pub fn from_page(page: &Page<'_>, corners: Corners) -> Quad {
    let PageBox { x0, y0, .. } = page.intersected_crop_box();
    let (width, height) = page.base_dimensions();
    let (width, height) = (f64::from(width), f64::from(height));
    Quad(corners.map(|(x, y)| {
        let (right, down) = (x - x0, y0 + height - y);
        let (x, y) = match page.rotation() {
            Rotation::None => (right, down),
            Rotation::Horizontal => (height - down, right),
            Rotation::Flipped => (width - right, height - down),
            Rotation::FlippedHorizontal => (down, width - right),
        };
        [x as f32, y as f32]
    }))
}
