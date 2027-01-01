//! Turns annotations into objects.

use hayro_syntax::object::dict::keys::{AP, AS, C, RECT};
use hayro_syntax::object::{Dict, Rect as PageBox};
use hayro_syntax::page::{Page, Rotation};

use crate::changes::{Annotation, Markup, MarkupKind, Quad};
use crate::traces::Entries;
use crate::value::Value;
use crate::write::{self, Reference};
use crate::{EditError, existing};

/// How far the box of a drawing reaches beyond what is drawn, in points. Cut off right at their
/// edges, areas would lose some of the pixels that they cover in part.
const MARGIN: f64 = 1.0;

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
    /// Draws `annotation` on `page`, with `opacity` from 0 to 1.
    pub fn new(annotation: &Annotation, opacity: f64, page: &Page<'_>) -> Result<Self, EditError> {
        match annotation {
            Annotation::Markup(markup) => Self::markup(markup, opacity, page),
        }
    }

    fn markup(markup: &Markup, opacity: f64, page: &Page<'_>) -> Result<Self, EditError> {
        if markup.areas.is_empty() || !markup.areas.iter().all(Quad::is_area) {
            return Err(EditError::InvalidChanges("a marking without an area"));
        }
        let shapes = markup.shapes();
        let shapes: Vec<Corners> = shapes.iter().map(|shape| to_page(page, shape)).collect();
        let [left, bottom, right, top] = bounds(shapes.as_flattened());
        let bounds = [left - MARGIN, bottom - MARGIN, right + MARGIN, top + MARGIN];
        let color = markup.color.map(|share| f64::from(share) / 255.0);

        // Drawn straight onto the page and not as a group: hayro as published would multiply a
        // group with nothing, and other programs that use it would hide the text below.
        let mut state = Vec::new();
        if markup.kind == MarkupKind::Highlight {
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

        for share in color {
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
        Ok(Self {
            bounds,
            color,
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
        let Annotation::Markup(markup) = annotation;
        let name = |name: &[u8]| Value::Name(name.to_vec());
        // Top left, top right, bottom left, bottom right. The standard says it differently, but
        // all programs do it this way.
        let corners = markup.areas.iter().flat_map(|area| to_page(page, area));
        let corners = corners.flat_map(|(x, y)| [x, y]);
        let mut entries = vec![
            (b"Type".to_vec(), name(b"Annot")),
            (b"Subtype".to_vec(), name(existing::name_of(markup.kind))),
            (b"QuadPoints".to_vec(), numbers(corners)),
            // To be printed as well.
            (b"F".to_vec(), Value::Integer(4)),
            (b"P".to_vec(), Value::New(page_reference)),
        ];
        let drawn = self.drawn_by(appearance).into_iter();
        entries.extend(drawn.map(|(key, value)| (key.to_vec(), value)));
        Value::Dict(entries)
    }

    /// Returns an annotation of the opened file as it is to be if the stream `appearance` draws it
    /// from now on.
    pub fn redrawn<'a>(&self, annotation: &Dict<'a>, appearance: Reference) -> Value<'a> {
        let drawn = self.drawn_by(appearance).into_iter();
        let mut entries: Entries<'a> = drawn.map(|(key, value)| (key, Some(value))).collect();
        // Which one of several appearances to take.
        entries.insert(AS, None);
        Value::with(annotation, entries)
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
