//! Turns new annotations into objects.

use hayro_syntax::object::Rect as PageBox;
use hayro_syntax::page::{Page, Rotation};

use crate::changes::{Highlight, Rect};
use crate::write::{self, Reference};
use crate::{Annotation, EditError};

/// The objects of an annotation, without the entries that refer to other objects.
pub struct Objects {
    /// Entries of the annotation itself.
    pub annotation: Vec<u8>,
    /// Entries of the stream that draws it.
    pub appearance: Vec<u8>,
    /// What draws it, so that it looks the same in every reader.
    pub content: Vec<u8>,
}

impl Objects {
    /// Describes `annotation` on `page`.
    pub fn new(annotation: &Annotation, page: &Page<'_>) -> Result<Self, EditError> {
        match annotation {
            Annotation::Highlight(highlight) => Self::highlight(highlight, page),
        }
    }

    fn highlight(highlight: &Highlight, page: &Page<'_>) -> Result<Self, EditError> {
        let is_area = |r: &Rect| {
            let sides = [r.x0, r.y0, r.x1, r.y1];
            sides.iter().all(|side| side.is_finite()) && r.x0 < r.x1 && r.y0 < r.y1
        };
        if highlight.areas.is_empty() || !highlight.areas.iter().all(is_area) {
            return Err(EditError::InvalidChanges("a highlight without an area"));
        }
        let areas: Vec<[(f64, f64); 4]> = highlight
            .areas
            .iter()
            .map(|r| {
                [(r.x0, r.y0), (r.x1, r.y0), (r.x0, r.y1), (r.x1, r.y1)]
                    .map(|(x, y)| to_page(page, f64::from(x), f64::from(y)))
            })
            .collect();
        let bounds = bounds(areas.as_flattened());
        let color = highlight.color.map(|share| f64::from(share) / 255.0);

        let mut annotation = b"/Type/Annot/Subtype/Highlight/Rect".to_vec();
        numbers(&mut annotation, &bounds);
        // Top left, top right, bottom left, bottom right. The standard says it differently, but
        // all programs do it this way.
        annotation.extend(b"/QuadPoints");
        let points = areas.as_flattened().iter().flat_map(|(x, y)| [*x, *y]);
        numbers(&mut annotation, &points.collect::<Vec<_>>());
        annotation.extend(b"/C");
        numbers(&mut annotation, &color);
        // To be printed as well.
        annotation.extend(b"/F 4");

        // Drawn straight onto the page and not as a group: hayro would multiply a group with
        // nothing, and the text below would be gone.
        let resources = "/Resources<</ExtGState<</G<</Type/ExtGState/BM/Multiply>>>>>>";
        let mut appearance = format!("/Type/XObject/Subtype/Form{resources}/BBox").into_bytes();
        numbers(&mut appearance, &bounds);

        let mut content = b"/G gs".to_vec();
        for share in color {
            write::decimal(&mut content, share);
        }
        content.extend(b" rg");
        for [top_left, top_right, bottom_left, bottom_right] in areas {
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
            annotation,
            appearance,
            content,
        })
    }

    /// Writes the annotation as an object that is on `page` and is drawn by `appearance`.
    pub fn write_annotation(&self, out: &mut Vec<u8>, page: Reference, appearance: Reference) {
        out.extend(b"<<");
        out.extend(&self.annotation);
        out.extend(b"/P");
        write::reference(out, page);
        out.extend(b"/AP<</N");
        write::reference(out, appearance);
        out.extend(b">>>>");
    }

    /// Writes the stream that draws the annotation.
    pub fn write_appearance(&self, out: &mut Vec<u8>) {
        write::stream(out, &self.appearance, &self.content);
    }
}

fn numbers(out: &mut Vec<u8>, numbers: &[f64]) {
    out.push(b'[');
    for number in numbers {
        write::decimal(out, *number);
    }
    out.push(b']');
}

/// Returns the left, bottom, right and top side of what contains all `points`.
fn bounds(points: &[(f64, f64)]) -> [f64; 4] {
    let start = [f64::MAX, f64::MAX, f64::MIN, f64::MIN];
    points.iter().fold(start, |[x0, y0, x1, y1], (x, y)| {
        [x0.min(*x), y0.min(*y), x1.max(*x), y1.max(*y)]
    })
}

/// Turns a point from the top-left corner of the page as it is shown into the coordinates that
/// the page itself uses.
fn to_page(page: &Page<'_>, x: f64, y: f64) -> (f64, f64) {
    let PageBox { x0, y0, .. } = page.intersected_crop_box();
    let (width, height) = page.base_dimensions();
    let (width, height) = (f64::from(width), f64::from(height));
    // From the top-left corner before the rotation.
    let (right, down) = match page.rotation() {
        Rotation::None => (x, y),
        Rotation::Horizontal => (y, height - x),
        Rotation::Flipped => (width - x, height - y),
        Rotation::FlippedHorizontal => (width - y, x),
    };
    (x0 + right, y0 + height - down)
}
