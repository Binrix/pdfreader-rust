//! Paints changed markings and notes onto the pictures that the window already has.
//!
//! Until the changed file has been worked out and drawn, the old picture of a page stays. The
//! user would wait for a marking on a large scan for a tenth of a second and more. So it is
//! painted onto that picture, the same way as the renderer does it: the pictures that come later
//! look the same, and nobody sees the change.
//!
//! What cannot be painted stays as it was until then. Lines and notes cannot be taken away again,
//! because nobody knows what is below them, and neither can what another program has drawn.

use std::collections::BTreeMap;

use blatt_doc::{AnnotationId, Annotations};
use blatt_pdf::{Annotation, Existing, Layer, Quad, Revised};
use blatt_render::Size;

use crate::turns::Turn;

/// What is painted onto a page.
#[derive(Debug, Clone, PartialEq)]
pub struct Stroke {
    /// In points of the opened file.
    shapes: Vec<Quad>,
    paint: Paint,
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Paint {
    /// Multiplies each of the three colors with a number. Above 1, it takes back another one.
    Tint([f32; 3]),
    /// Lies above what has been there.
    Cover([u8; 3]),
}

/// What an annotation looks like in the picture of its page.
enum Look {
    /// It is not there.
    Gone,
    /// Another program has drawn it, so nobody knows.
    Foreign,
    /// Blatt has drawn it, or it is about to.
    Ours(Annotation),
}

impl Look {
    /// Returns the looks of an annotation that the opened file has on this `page`.
    fn of(page: u32, existing: &Existing, annotations: &Annotations) -> Self {
        let old = &existing.annotation;
        match annotations.revision(page, existing.index as u32) {
            Some(Revised::Deleted) => Self::Gone,
            Some(Revised::Edited(edit)) => {
                // The same rule by which the file gets another picture of it. Where a note has gone,
                // Blatt's sign stands in for that of another program until the new file is there.
                let is_redrawn = edit.color.is_some()
                    || edit.text.is_some() && !old.text().is_empty()
                    || edit.place.is_some()
                    || !existing.is_drawn;
                match is_redrawn {
                    true => Self::Ours(old.edited(edit)),
                    false => Self::Foreign,
                }
            }
            _ if existing.is_drawn => Self::Foreign,
            _ => Self::Ours(old.clone()),
        }
    }
}

/// Returns what turns the one into the other on a page that the user has turned by so many
/// `quarter_turns`, or nothing if that cannot be painted.
fn between(before: &Look, after: &Look, quarter_turns: u8) -> Vec<Stroke> {
    let layers = |look: &Look| match look {
        Look::Ours(annotation) => annotation.layers(quarter_turns),
        Look::Gone | Look::Foreign => Vec::new(),
    };
    let (old, new) = (layers(before), layers(after));
    if old == new {
        return Vec::new();
    }
    // Something opaque can be painted over anything, and a new marking goes where nothing is.
    let is_note = matches!(after, Look::Ours(Annotation::Note(_)));
    if matches!(before, Look::Foreign) && !is_note || matches!(after, Look::Foreign) {
        return Vec::new();
    }
    let tint = |layers: &[Layer]| {
        let tint = layers.iter().find(|layer| layer.is_tint);
        tint.map_or([1.0; 3], |layer| {
            layer.color.map(|share| f32::from(share) / 255.0)
        })
    };
    let mut strokes = Vec::new();
    if old.iter().chain(&new).any(|layer| layer.is_tint) {
        let (from, to) = (tint(&old), tint(&new));
        // Nothing leads back from black.
        if from.iter().all(|share| *share >= 0.1) {
            let layers = if new.is_empty() { old } else { new };
            strokes.extend(layers.into_iter().map(|layer| Stroke {
                shapes: layer.shapes,
                paint: Paint::Tint(std::array::from_fn(|c| to[c] / from[c])),
            }));
        }
        return strokes;
    }
    strokes.extend(new.into_iter().map(|layer| Stroke {
        shapes: layer.shapes,
        paint: Paint::Cover(layer.color),
    }));
    strokes
}

/// Returns what to paint onto a page of the opened file to get from the annotations `before` to
/// those `after`. `in_file` are those that the page has in the file, and the user has turned it by
/// so many `quarter_turns`.
pub fn strokes(
    page: u32,
    quarter_turns: u8,
    in_file: &[Existing],
    before: &Annotations,
    after: &Annotations,
) -> Vec<Stroke> {
    let revised = in_file.iter().filter(|existing| {
        let index = existing.index as u32;
        // Those that are half opaque are left to the renderer.
        existing.opacity == 1.0 && before.revision(page, index) != after.revision(page, index)
    });
    let revised = revised.flat_map(|existing| {
        let look = |annotations| Look::of(page, existing, annotations);
        between(&look(before), &look(after), quarter_turns)
    });
    let new_on = |annotations: &Annotations| -> BTreeMap<AnnotationId, Annotation> {
        let new = annotations.added().filter(|(_, new)| new.page == page);
        new.map(|(id, new)| (id, new.annotation.clone())).collect()
    };
    let (old, new) = (new_on(before), new_on(after));
    let gone = old.keys().filter(|id| !new.contains_key(id));
    let changed = gone.chain(new.keys()).flat_map(|id| {
        let look = |all: &BTreeMap<AnnotationId, Annotation>| {
            all.get(id).cloned().map_or(Look::Gone, Look::Ours)
        };
        between(&look(&old), &look(&new), quarter_turns)
    });
    revised.chain(changed).collect()
}

/// Where the points of the opened file are in the picture of a page.
#[derive(Debug, Clone, Copy)]
pub struct Projection {
    turn: Turn,
    /// Pixels per point across and down the page.
    scale: [f64; 2],
}

impl Projection {
    /// Describes a page of `size` points, turned by `turn`, whose picture has this many `pixels`.
    pub fn new(turn: Turn, size: Size, pixels: (u32, u32)) -> Self {
        Self {
            turn,
            scale: [
                f64::from(pixels.0) / f64::from(size.width),
                f64::from(pixels.1) / f64::from(size.height),
            ],
        }
    }

    fn on_picture(&self, [x, y]: [f32; 2]) -> [f64; 2] {
        let p = self.turn.shown(blatt_text::Point { x, y });
        [
            f64::from(p.x) * self.scale[0],
            f64::from(p.y) * self.scale[1],
        ]
    }
}

/// A shape in pixels of a page.
struct Shape {
    form: Form,
    /// Left, top, right and bottom side of what it covers.
    bounds: [f64; 4],
}

enum Form {
    /// A corner, and the unit vectors along two sides with their lengths.
    Parallelogram([f64; 2], [([f64; 2], f64); 2]),
    /// The corners, one after the other on the way around.
    Any([[f64; 2]; 4]),
}

impl Shape {
    fn new(quad: &Quad, projection: &Projection) -> Self {
        let corners = quad.0.map(|corner| projection.on_picture(corner));
        let [corner, right, below, last] = corners;
        let side = |to: [f64; 2]| {
            let along = [to[0] - corner[0], to[1] - corner[1]];
            let length = along[0].hypot(along[1]).max(f64::MIN_POSITIVE);
            (along.map(|part| part / length), length)
        };
        let start = [f64::MAX, f64::MAX, f64::MIN, f64::MIN];
        let bounds = corners.iter().fold(start, |[x0, y0, x1, y1], &[x, y]| {
            [x0.min(x), y0.min(y), x1.max(x), y1.max(y)]
        });
        let is_parallel = (0..2).all(|i| {
            let expected = right[i] + below[i] - corner[i];
            (last[i] - expected).abs() < 0.01
        });
        let form = match is_parallel {
            true => Form::Parallelogram(corner, [side(right), side(below)]),
            false => Form::Any([corner, right, last, below]),
        };
        Self { form, bounds }
    }

    /// Adds how much the shape covers of each pixel in a part of a row, of which the first has its
    /// center at this point. That is exact for upright ones, and close to it for lines of text that
    /// are tilted.
    fn cover(&self, [x, y]: [f64; 2], covered: &mut [f32]) {
        // Each form has a loop of its own. To tell them apart at every pixel takes longer.
        match &self.form {
            Form::Parallelogram(corner, sides) => add(covered, x, |x| {
                let from = [x - corner[0], y - corner[1]];
                let share = sides.iter().map(|(along, length)| {
                    let at = from[0] * along[0] + from[1] * along[1];
                    ((at + 0.5).min(*length) - (at - 0.5).max(0.0)).clamp(0.0, 1.0)
                });
                share.product()
            }),
            Form::Any(corners) => add(covered, x, |x| area_within(corners, x, y)),
        }
    }
}

/// Adds the share of each pixel in a part of a row, of which the first has its center at this `x`.
fn add(covered: &mut [f32], x: f64, share: impl Fn(f64) -> f64) {
    for (i, covered) in (0..).zip(covered) {
        // Where two lines of text touch, each covers a part of the pixel.
        *covered = (*covered + share(x + f64::from(i)) as f32).min(1.0);
    }
}

/// Returns the size of the part of a shape that is in the pixel with its center at this point.
fn area_within(corners: &[[f64; 2]; 4], x: f64, y: f64) -> f64 {
    let mut left = corners.to_vec();
    // Cuts away what is beyond each of the four sides.
    for (axis, side, sign) in [
        (0, x - 0.5, 1.0),
        (0, x + 0.5, -1.0),
        (1, y - 0.5, 1.0),
        (1, y + 0.5, -1.0),
    ] {
        let inside = |p: &[f64; 2]| (p[axis] - side) * sign;
        let mut cut = Vec::with_capacity(left.len() + 1);
        for (i, to) in left.iter().enumerate() {
            let from = left[(i + left.len() - 1) % left.len()];
            let (a, b) = (inside(&from), inside(to));
            if (a < 0.0) != (b < 0.0) {
                let share = a / (a - b);
                cut.push([0, 1].map(|i| from[i] + (to[i] - from[i]) * share));
            }
            if b >= 0.0 {
                cut.push(*to);
            }
        }
        left = cut;
    }
    let next = left.iter().cycle().skip(1);
    let doubled = left
        .iter()
        .zip(next)
        .map(|(a, b)| a[0] * b[1] - a[1] * b[0]);
    (doubled.sum::<f64>() / 2.0).abs()
}

/// Strokes on a part of the picture of a page.
pub struct Touch {
    /// Left, top, right and bottom side, in pixels of the page.
    area: [f64; 4],
    strokes: Vec<(Paint, Vec<Shape>)>,
}

impl Touch {
    /// Finds which of the `strokes` reach an area of the page: left, top, width and height in
    /// pixels. Returns `None` if none of them does.
    pub fn on(
        strokes: &[Stroke],
        projection: &Projection,
        [left, top, width, height]: [u32; 4],
    ) -> Option<Self> {
        let area = [left, top, left + width, top + height].map(f64::from);
        let is_here = |shape: &Shape| {
            let [x0, y0, x1, y1] = shape.bounds;
            x0 < area[2] && y0 < area[3] && x1 > area[0] && y1 > area[1]
        };
        let here = strokes.iter().filter_map(|stroke| {
            let shapes = stroke.shapes.iter();
            let shapes = shapes.map(|quad| Shape::new(quad, projection));
            let shapes: Vec<Shape> = shapes.filter(is_here).collect();
            (!shapes.is_empty()).then_some((stroke.paint, shapes))
        });
        let strokes: Vec<_> = here.collect();
        (!strokes.is_empty()).then_some(Self { area, strokes })
    }

    /// Paints them onto the opaque pixels of the area, which are RGBA and row by row.
    pub fn paint(&self, rgba: &mut [u8]) {
        let [left, top, right, _] = self.area;
        let width = (right - left) as usize;
        let (pixels, _) = rgba.as_chunks_mut::<4>();
        // How much of each pixel in a row is covered.
        let mut covered = vec![0.0f32; width];
        for (paint, shapes) in &self.strokes {
            for (y, pixels) in (0..).zip(pixels.chunks_exact_mut(width)) {
                let y = top + f64::from(y) + 0.5;
                let in_row = shapes.iter().filter(|shape| {
                    let [_, y0, _, y1] = shape.bounds;
                    y0 < y + 0.5 && y1 > y - 0.5
                });
                let mut is_touched = false;
                covered.fill(0.0);
                for shape in in_row {
                    is_touched = true;
                    let [x0, _, x1, _] = shape.bounds;
                    let first = ((x0 - left).floor().max(0.0) as usize).min(width);
                    let last = ((x1 - left).ceil().max(0.0) as usize).min(width);
                    let x = left + first as f64 + 0.5;
                    shape.cover([x, y], &mut covered[first..last.max(first)]);
                }
                if is_touched {
                    let pixels = pixels.iter_mut().zip(&covered);
                    for (pixel, covered) in pixels.filter(|(_, covered)| **covered > 0.0) {
                        paint.onto(pixel, *covered);
                    }
                }
            }
        }
    }
}

impl Paint {
    /// Changes an opaque pixel of which this share is `covered`.
    fn onto(self, pixel: &mut [u8; 4], covered: f32) {
        for (c, share) in pixel.iter_mut().take(3).enumerate() {
            let old = f32::from(*share);
            let new = match self {
                Self::Tint(factor) => (old * factor[c]).min(255.0),
                Self::Cover(color) => f32::from(color[c]),
            };
            *share = (old + (new - old) * covered).round() as u8;
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use blatt_doc::{
        AddAnnotations, DeleteAnnotations, EditAnnotations, History, NewAnnotation, Pages,
        Rotation, State,
    };
    use blatt_pdf::{Changes, Edit, Markup, MarkupKind, Note, Original, PdfFile};
    use blatt_render::{CancelToken, Priority, Renderer, TileGrid, TileRequest};
    use blatt_render_hayro::HayroRenderer;
    use blatt_testkit::pdf;

    use super::*;
    use crate::marks::tests::marking;
    use crate::turns::turned;

    const YELLOW: [u8; 3] = [255, 230, 51];
    const GREEN: [u8; 3] = [140, 235, 140];

    /// A page with gray and colored areas.
    const CONTENT: &str = "0.9 0.5 0.2 rg 20 20 120 60 re f 0.3 g 60 50 60 120 re f \
                           0 g 30 100 140 8 re f";

    /// Draws the first page after changes.
    fn drawn(file: &PdfFile, changes: &Changes, scale: f32) -> blatt_render::Tile {
        let original = Original::open(file).unwrap();
        let file = file.with_data(original.append(changes).unwrap());
        let renderer = HayroRenderer::new();
        let doc = renderer.open(&file).unwrap();
        let size = renderer.page_size(&doc, 0).unwrap();
        let request = TileRequest {
            page: 0,
            scale,
            edge: TileGrid::whole_page(size, scale).edge,
            col: 0,
            row: 0,
            priority: Priority::Visible,
        };
        let tile = renderer.render_tile(&doc, &request, &CancelToken::new());
        tile.unwrap().unwrap()
    }

    fn tilted() -> Quad {
        let at = |x: f32, y: f32| [30.0 + 96.0 * x - 5.6 * y, 60.0 + 28.0 * x + 19.2 * y];
        Quad([at(0.0, 0.0), at(1.0, 0.0), at(0.0, 1.0), at(1.0, 1.0)])
    }

    /// Returns by how much the pixels of two pictures differ at most, and on average.
    fn difference(a: &[u8], b: &[u8]) -> (u8, f64) {
        assert_eq!(a.len(), b.len());
        let all = || a.iter().zip(b).map(|(a, b)| a.abs_diff(*b));
        let sum: u64 = all().map(u64::from).sum();
        (all().max().unwrap(), sum as f64 / a.len() as f64)
    }

    #[test]
    fn what_is_painted_looks_like_what_is_drawn() {
        let file = PdfFile::new(pdf::one_page("/MediaBox [0 0 200 200]", CONTENT));
        let upright = Quad::upright(25.3, 70.4, 150.7, 84.9);
        let next = Quad::upright(20.0, 84.9, 90.0, 99.0);
        let lines: Arc<[Quad]> = [upright, next].into();
        for kind in [
            MarkupKind::Highlight,
            MarkupKind::Underline,
            MarkupKind::StrikeOut,
        ] {
            let areas = [lines.clone(), [tilted()].into()];
            let markups = areas.map(|areas| Markup::new(kind, areas, YELLOW));
            let markups = markups.map(Annotation::Markup);
            for (annotation, limit) in markups.into_iter().zip([2, 40]) {
                for quarters in 0..4 {
                    let scale = 1.7;
                    let mut changes = Changes::none(1);
                    changes.pages[0].quarter_turns = quarters;
                    let mut picture = drawn(&file, &changes, scale);
                    changes.pages[0].annotations = vec![annotation.clone()];
                    let expected = drawn(&file, &changes, scale);

                    let rotation = Rotation::from_quarters(quarters);
                    let size = turned(
                        Size {
                            width: 200.0,
                            height: 200.0,
                        },
                        rotation,
                    );
                    let pixels = (picture.width, picture.height);
                    let projection = Projection::new(Turn::new(rotation, size), size, pixels);
                    let strokes = between(&Look::Gone, &Look::Ours(annotation.clone()), quarters);
                    let area = [0, 0, pixels.0, pixels.1];
                    let before = picture.rgba.clone();
                    let touch = Touch::on(&strokes, &projection, area).unwrap();
                    touch.paint(&mut picture.rgba);
                    assert_ne!(picture.rgba, before);
                    let (most, average) = difference(&picture.rgba, &expected.rgba);
                    assert!(most <= limit, "{kind:?} {quarters}: {most}");
                    assert!(average < 0.3, "{kind:?} {quarters}: {average}");
                }
            }
        }
    }

    #[test]
    fn a_highlight_can_be_recolored_and_taken_back() {
        let highlight = |color| {
            let area = Quad::upright(2.0, 1.0, 6.0, 3.0);
            Look::Ours(marking(MarkupKind::Highlight, area, color))
        };
        let size = Size {
            width: 8.0,
            height: 4.0,
        };
        let projection = Projection::new(Turn::new(Rotation::R0, size), size, (8, 4));
        let go = |rgba: &mut Vec<u8>, before: &Look, after: &Look| {
            let touch = Touch::on(&between(before, after, 0), &projection, [0, 0, 8, 4]);
            touch.unwrap().paint(rgba);
        };
        let gray = |i: usize| (i * 7 % 256) as u8;
        let paper: Vec<u8> = (0..32)
            .flat_map(|i| [gray(i), gray(3 * i), gray(i), 255])
            .collect();
        let mut picture = paper.clone();
        let (none, yellow, green) = (Look::Gone, highlight(YELLOW), highlight(GREEN));
        go(&mut picture, &none, &yellow);
        assert_ne!(picture, paper);
        go(&mut picture, &yellow, &green);
        let mut expected = paper.clone();
        go(&mut expected, &none, &green);
        assert!(difference(&picture, &expected).0 <= 2);
        go(&mut picture, &green, &none);
        assert!(difference(&picture, &paper).0 <= 3);
    }

    #[test]
    fn only_what_has_changed_is_painted() {
        let area = Quad::upright(0.0, 0.0, 10.0, 10.0);
        let add = |page, kind| NewAnnotation {
            page,
            annotation: marking(kind, area, YELLOW),
        };
        let mut history = History::new(State::new(Pages::from_count(2)));
        let mut step = |command| {
            let before = history.state().annotations.clone();
            assert!(history.execute(command));
            [0, 1].map(|page| strokes(page, 0, &[], &before, &history.state().annotations))
        };
        let [first, second] = step(Box::new(AddAnnotations::new([
            add(0, MarkupKind::Highlight),
            add(1, MarkupKind::Underline),
            add(1, MarkupKind::Highlight),
        ])));
        assert_eq!((first.len(), second.len()), (1, 2));
        let new = AnnotationId::New;
        let [first, second] = step(Box::new(EditAnnotations::recolor([
            (new(0), GREEN),
            (new(1), GREEN),
        ])));
        assert!(matches!(
            first[..],
            [Stroke {
                paint: Paint::Tint(_),
                ..
            }]
        ));
        assert_eq!(second[..].len(), 1);
        assert_eq!(second[0].paint, Paint::Cover(GREEN));
        // Nobody knows what is below the line.
        let [first, second] = step(Box::new(DeleteAnnotations::new([new(0), new(1), new(2)])));
        assert_eq!((first.len(), second.len()), (1, 1));
        assert!(matches!(second[0].paint, Paint::Tint(_)));
    }

    /// An annotation of the opened file at place 7 of its page.
    fn existing(annotation: Annotation, is_drawn: bool) -> Existing {
        Existing {
            index: 7,
            annotation,
            opacity: 1.0,
            is_drawn,
            is_locked: false,
            is_text_locked: false,
            author: "".into(),
            answers: Vec::new(),
            group: [7].into(),
        }
    }

    /// Returns the states that lead from one of these edits to the next, and at last away with it.
    fn states(edits: &[Edit]) -> Vec<Annotations> {
        let id = AnnotationId::InFile { page: 0, index: 7 };
        let mut history = History::new(State::new(Pages::from_count(1)));
        let mut states = vec![history.state().annotations.clone()];
        for edit in edits {
            history.execute(Box::new(EditAnnotations::new([(id, edit.clone())])));
            states.push(history.state().annotations.clone());
        }
        history.execute(Box::new(DeleteAnnotations::new([id])));
        states.push(history.state().annotations.clone());
        states
    }

    #[test]
    fn another_color_is_painted_over_one_by_blatt_but_not_over_a_foreign_one() {
        let area = Quad::upright(0.0, 0.0, 10.0, 10.0);
        let highlight = marking(MarkupKind::Highlight, area, [51, 102, 153]);
        let states = states(&[YELLOW, GREEN].map(Edit::recolored));
        for is_drawn in [true, false] {
            let in_file = [existing(highlight.clone(), is_drawn)];
            let is_painted = |from: usize, to: usize| {
                !strokes(0, 0, &in_file, &states[from], &states[to]).is_empty()
            };
            // That without a picture of its own has been drawn by Blatt from the beginning.
            for (from, to) in [(0, 1), (1, 0), (0, 3), (3, 0)] {
                assert_eq!(is_painted(from, to), !is_drawn, "{from} {to}");
            }
            assert!(is_painted(1, 2) && is_painted(2, 1) && is_painted(2, 3));
            assert!(!is_painted(1, 1));
        }
    }

    #[test]
    fn notes_cover_whatever_is_below_them() {
        let note = Annotation::Note(Note::new([0.0, 0.0], YELLOW, "Old"));
        let states = states(&[
            Edit::moved([30.0, 0.0]),
            Edit::rewritten("New"),
            Edit::rewritten("Newer"),
        ]);
        let counts = |is_drawn: bool| -> Vec<usize> {
            let in_file = [existing(note.clone(), is_drawn)];
            let pairs = states.windows(2);
            let strokes = pairs.map(|pair| strokes(0, 0, &in_file, &pair[0], &pair[1]).len());
            strokes.collect()
        };
        // What a note says cannot be seen, and nobody knows what has been below it.
        assert_eq!(counts(true), [3, 0, 0, 0]);
        assert_eq!(counts(false), [3, 0, 0, 0]);
    }

    #[test]
    fn a_painted_note_looks_like_a_drawn_one() {
        let file = PdfFile::new(pdf::one_page("/MediaBox [0 0 200 200]", CONTENT));
        let note = Annotation::Note(Note::new([61.3, 72.8], GREEN, ""));
        for quarters in 0..4 {
            let mut changes = Changes::none(1);
            changes.pages[0].quarter_turns = quarters;
            let mut picture = drawn(&file, &changes, 1.7);
            changes.pages[0].annotations = vec![note.clone()];
            let expected = drawn(&file, &changes, 1.7);
            let size = Size {
                width: 200.0,
                height: 200.0,
            };
            let turn = Turn::new(Rotation::from_quarters(quarters), size);
            let projection = Projection::new(turn, size, (picture.width, picture.height));
            let strokes = between(&Look::Gone, &Look::Ours(note.clone()), quarters);
            let area = [0, 0, picture.width, picture.height];
            let touch = Touch::on(&strokes, &projection, area).unwrap();
            touch.paint(&mut picture.rgba);
            let (most, average) = difference(&picture.rgba, &expected.rgba);
            assert!(most <= 6, "{quarters}: {most}");
            assert!(average < 0.01, "{quarters}: {average}");
        }
    }

    #[test]
    fn pictures_beside_a_stroke_are_left_alone() {
        let area = Quad::upright(10.0, 10.0, 20.0, 20.0);
        let highlight = marking(MarkupKind::Highlight, area, YELLOW);
        let size = Size {
            width: 100.0,
            height: 100.0,
        };
        let projection = Projection::new(Turn::new(Rotation::R0, size), size, (100, 100));
        let strokes = between(&Look::Gone, &Look::Ours(highlight), 0);
        assert!(Touch::on(&strokes, &projection, [15, 15, 1, 1]).is_some());
        for area in [[30, 0, 20, 50], [0, 20, 50, 20], [0, 0, 10, 10]] {
            assert!(Touch::on(&strokes, &projection, area).is_none(), "{area:?}");
        }
    }
}
