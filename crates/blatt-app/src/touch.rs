//! Paints changed markings onto the pictures that the window already has.
//!
//! Until the changed file has been worked out and drawn, the old picture of a page stays. The
//! user would wait for a marking on a large scan for a tenth of a second and more. So it is
//! painted onto that picture, the same way as the renderer does it: the pictures that come later
//! look the same, and nobody sees the change.
//!
//! What cannot be painted stays as it was until then. A line cannot be taken away again, because
//! nobody knows what is below it, and neither can markings that another program has drawn.

use blatt_doc::{AnnotationId, Annotations};
use blatt_pdf::{Annotation, Markup, MarkupKind, Quad, Revised};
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

impl Stroke {
    /// Returns what turns the one into the other, or `None` if that cannot be painted.
    fn between(before: Option<&Markup>, after: Option<&Markup>) -> Option<Self> {
        let markup = after.or(before)?;
        let paint = match markup.kind {
            MarkupKind::Highlight => {
                let shares = |markup: Option<&Markup>| {
                    let color = markup.map_or([255; 3], |markup| markup.color);
                    color.map(|share| f32::from(share) / 255.0)
                };
                let (old, new) = (shares(before), shares(after));
                // Nothing leads back from black.
                if old.iter().any(|share| *share < 0.1) {
                    return None;
                }
                Paint::Tint(std::array::from_fn(|c| new[c] / old[c]))
            }
            _ => Paint::Cover(after?.color),
        };
        Some(Self {
            shapes: markup.shapes(),
            paint,
        })
    }
}

/// Returns what to paint onto a page of the opened file to get from the annotations `before` to
/// those `after`.
pub fn strokes(page: u32, before: &Annotations, after: &Annotations) -> Vec<Stroke> {
    let new_on = |annotations: &Annotations| -> Vec<(AnnotationId, Annotation)> {
        let new = annotations.added().filter(|(_, new)| new.page == page);
        new.map(|(id, new)| (id, new.annotation.clone())).collect()
    };
    let (old, new) = (new_on(before), new_on(after));
    let find = |all: &[(AnnotationId, Annotation)], id| {
        let found = all.iter().find(|(other, _)| *other == id);
        found.and_then(|(_, annotation)| match annotation {
            Annotation::Markup(markup) => Some(markup.clone()),
            _ => None,
        })
    };
    let gone = old.iter().filter(|(id, _)| find(&new, *id).is_none());
    let ids = gone.chain(&new).map(|(id, _)| *id);
    let changed = ids.filter_map(|id| {
        let (before, after) = (find(&old, id), find(&new, id));
        let has_changed = before != after;
        has_changed.then(|| Stroke::between(before.as_ref(), after.as_ref()))?
    });
    changed.collect()
}

/// Returns what to paint for a marking of the opened file that was drawn by Blatt already, because
/// it has had another color before.
pub fn recolored(
    page: u32,
    markup: &Markup,
    index: u32,
    before: &Annotations,
    after: &Annotations,
) -> Option<Stroke> {
    let look = |annotations: &Annotations| match annotations.revision(page, index)? {
        Revised::Recolored(color) => Some(Markup {
            color,
            ..markup.clone()
        }),
        _ => None,
    };
    let (before, after) = (look(before)?, look(after)?);
    (before != after).then(|| Stroke::between(Some(&before), Some(&after)))?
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

/// A shape in pixels of a page: a corner, and the unit vectors along two sides with their lengths.
struct Shape {
    corner: [f64; 2],
    sides: [([f64; 2], f64); 2],
    /// Left, top, right and bottom side of what it covers.
    bounds: [f64; 4],
}

impl Shape {
    fn new(quad: &Quad, projection: &Projection) -> Self {
        let corners = quad.0.map(|corner| projection.on_picture(corner));
        let [corner, right, below, _] = corners;
        let side = |to: [f64; 2]| {
            let along = [to[0] - corner[0], to[1] - corner[1]];
            let length = along[0].hypot(along[1]).max(f64::MIN_POSITIVE);
            (along.map(|part| part / length), length)
        };
        let start = [f64::MAX, f64::MAX, f64::MIN, f64::MIN];
        let bounds = corners.iter().fold(start, |[x0, y0, x1, y1], &[x, y]| {
            [x0.min(x), y0.min(y), x1.max(x), y1.max(y)]
        });
        Self {
            corner,
            sides: [side(right), side(below)],
            bounds,
        }
    }

    /// Returns how much of the pixel with its center at this point the shape covers. That is exact
    /// for upright ones, and close to it for all others.
    fn coverage(&self, x: f64, y: f64) -> f32 {
        let from = [x - self.corner[0], y - self.corner[1]];
        let share = self.sides.iter().map(|(along, length)| {
            let at = from[0] * along[0] + from[1] * along[1];
            ((at + 0.5).min(*length) - (at - 0.5).max(0.0)).clamp(0.0, 1.0)
        });
        share.product::<f64>() as f32
    }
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
                    for (x, covered) in (first..).zip(&mut covered[first..last.max(first)]) {
                        let x = left + x as f64 + 0.5;
                        // Where two lines of text touch, each covers a part of the pixel.
                        *covered = (*covered + shape.coverage(x, y)).min(1.0);
                    }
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
        AddAnnotations, DeleteAnnotations, History, NewAnnotation, Pages, RecolorAnnotations,
        Rotation, State,
    };
    use blatt_pdf::{Changes, Original, PdfFile};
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
            let markups = [lines.clone(), [tilted()].into()].map(|areas| Markup {
                kind,
                areas,
                color: YELLOW,
            });
            for (markup, limit) in markups.into_iter().zip([2, 40]) {
                for quarters in 0..4 {
                    let scale = 1.7;
                    let mut changes = Changes::none(1);
                    changes.pages[0].quarter_turns = quarters;
                    let mut picture = drawn(&file, &changes, scale);
                    let annotation = Annotation::Markup(markup.clone());
                    changes.pages[0].annotations = vec![annotation];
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
                    let stroke = Stroke::between(None, Some(&markup)).unwrap();
                    let area = [0, 0, pixels.0, pixels.1];
                    let before = picture.rgba.clone();
                    let touch = Touch::on(&[stroke], &projection, area).unwrap();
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
        let markup = |color| Markup {
            kind: MarkupKind::Highlight,
            areas: [Quad::upright(2.0, 1.0, 6.0, 3.0)].into(),
            color,
        };
        let size = Size {
            width: 8.0,
            height: 4.0,
        };
        let projection = Projection::new(Turn::new(Rotation::R0, size), size, (8, 4));
        let go = |rgba: &mut Vec<u8>, before: Option<&Markup>, after: Option<&Markup>| {
            let stroke = Stroke::between(before, after).unwrap();
            let touch = Touch::on(&[stroke], &projection, [0, 0, 8, 4]);
            touch.unwrap().paint(rgba);
        };
        let gray = |i: usize| (i * 7 % 256) as u8;
        let paper: Vec<u8> = (0..32)
            .flat_map(|i| [gray(i), gray(3 * i), gray(i), 255])
            .collect();
        let mut picture = paper.clone();
        let (yellow, green) = (markup(YELLOW), markup(GREEN));
        go(&mut picture, None, Some(&yellow));
        assert_ne!(picture, paper);
        go(&mut picture, Some(&yellow), Some(&green));
        let mut expected = paper.clone();
        go(&mut expected, None, Some(&green));
        assert!(difference(&picture, &expected).0 <= 2);
        go(&mut picture, Some(&green), None);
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
            [0, 1].map(|page| strokes(page, &before, &history.state().annotations))
        };
        let [first, second] = step(Box::new(AddAnnotations::new([
            add(0, MarkupKind::Highlight),
            add(1, MarkupKind::Underline),
            add(1, MarkupKind::Highlight),
        ])));
        assert_eq!((first.len(), second.len()), (1, 2));
        let new = AnnotationId::New;
        let [first, second] = step(Box::new(RecolorAnnotations::new([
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

    #[test]
    fn another_color_is_painted_over_one_by_blatt_but_not_over_a_foreign_one() {
        let markup = Markup {
            kind: MarkupKind::Highlight,
            areas: [Quad::upright(0.0, 0.0, 10.0, 10.0)].into(),
            color: [1, 2, 3],
        };
        let id = AnnotationId::InFile { page: 0, index: 7 };
        let mut history = History::new(State::new(Pages::from_count(1)));
        let mut states = vec![history.state().annotations.clone()];
        for color in [YELLOW, GREEN] {
            history.execute(Box::new(RecolorAnnotations::new([(id, color)])));
            states.push(history.state().annotations.clone());
        }
        let between = |a: usize, b: usize| recolored(0, &markup, 7, &states[a], &states[b]);
        assert!(between(0, 1).is_none() && between(1, 0).is_none());
        assert!(between(1, 2).is_some() && between(2, 1).is_some());
        assert!(between(1, 1).is_none());
    }

    #[test]
    fn pictures_beside_a_stroke_are_left_alone() {
        let markup = Markup {
            kind: MarkupKind::Highlight,
            areas: [Quad::upright(10.0, 10.0, 20.0, 20.0)].into(),
            color: YELLOW,
        };
        let size = Size {
            width: 100.0,
            height: 100.0,
        };
        let projection = Projection::new(Turn::new(Rotation::R0, size), size, (100, 100));
        let strokes = [Stroke::between(None, Some(&markup)).unwrap()];
        assert!(Touch::on(&strokes, &projection, [15, 15, 1, 1]).is_some());
        for area in [[30, 0, 20, 50], [0, 20, 50, 20], [0, 0, 10, 10]] {
            assert!(Touch::on(&strokes, &projection, area).is_none(), "{area:?}");
        }
    }
}
