//! What can be changed in a file.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use crate::form::{FieldId, FieldKind, FieldValue, Filling, Form};

/// Everything that is to be different from the file as it was opened.
///
/// Changes do not build on each other: both ways of writing start from the opened file and need
/// the whole list every time.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Changes {
    /// All pages of the new file in their order. Pages that are missing here are left out.
    pub pages: Vec<Page>,
    /// What is in the fields of the form that somebody has filled in, by their places in
    /// [`Form::fields`](crate::Form::fields).
    pub fields: BTreeMap<FieldId, FieldValue>,
    /// Whether fields get a picture of which the file has none, or an outdated one. Then every
    /// reader shows what is in them.
    pub draws_fields: bool,
    /// Fields that nobody is to see, because something else is shown in their place.
    pub hidden_fields: BTreeSet<FieldId>,
}

impl Changes {
    /// Returns the changes that leave a file with `page_count` pages as it is.
    pub fn none(page_count: usize) -> Self {
        Self {
            pages: (0..page_count).map(Page::new).collect(),
            ..Self::default()
        }
    }

    /// Takes out what nobody is to save: the passwords in fields for these. Whoever has written one
    /// still sees that there is something in it.
    pub fn forget_passwords(&mut self, form: &Form) {
        for (id, value) in &mut self.fields {
            let kind = form.field(*id).map(|field| &field.kind);
            if let Some(FieldKind::Text {
                is_password: true, ..
            }) = kind
            {
                *value = FieldValue::text("");
            }
        }
    }

    /// Returns what is to be different about the form, or `None` if that is nothing.
    pub(crate) fn filling(&self) -> Option<Filling> {
        let is_needed =
            !self.fields.is_empty() || self.draws_fields || !self.hidden_fields.is_empty();
        is_needed.then(|| Filling {
            values: self.fields.clone(),
            draws_fields: self.draws_fields,
            hidden: self.hidden_fields.clone(),
            pages: self.pages.iter().map(|page| page.source as u32).collect(),
        })
    }

    /// Returns whether something that an annotation of the opened file says is not to be in the new
    /// one: because the annotation goes, or because it says something else.
    pub(crate) fn has_lost_words(&self) -> bool {
        let mut revised = self.pages.iter().flat_map(|page| page.revised.values());
        revised.any(Revised::loses_words)
    }
}

/// A page of the new file.
#[derive(Debug, Clone, PartialEq)]
pub struct Page {
    /// Zero-based index of the page in the opened file. None can be there twice.
    pub source: usize,
    /// Clockwise turns by 90° on top of the rotation that the page already has.
    pub quarter_turns: u8,
    /// New annotations, drawn in this order above the ones that the page already has.
    pub annotations: Vec<Annotation>,
    /// What becomes of the annotations that the page already has, by
    /// [their index](crate::Existing::index). All others stay as they are.
    pub revised: BTreeMap<usize, Revised>,
}

impl Page {
    /// Creates a page that looks like the page `source` of the opened file.
    pub fn new(source: usize) -> Self {
        Self {
            source,
            quarter_turns: 0,
            annotations: Vec::new(),
            revised: BTreeMap::new(),
        }
    }

    pub(crate) fn is_changed(&self) -> bool {
        !self.quarter_turns.is_multiple_of(4)
            || !self.annotations.is_empty()
            || !self.revised.is_empty()
    }
}

/// What becomes of an annotation that is already in the opened file.
#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
pub enum Revised {
    /// It is different in some ways. All else that it says stays.
    Edited(Edit),
    /// It goes, and with it [its whole group](crate::Existing::group).
    Deleted,
}

impl Revised {
    fn loses_words(&self) -> bool {
        match self {
            Self::Edited(edit) => edit.text.is_some(),
            Self::Deleted => true,
        }
    }
}

/// What is to be different about an annotation.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Edit {
    /// Red, green and blue.
    pub color: Option<[u8; 3]>,
    /// What somebody has written in it or about it; empty to take that away.
    pub text: Option<Arc<str>>,
    /// Where the top-left corner of a note is, in the coordinates of [`Quad`].
    pub place: Option<[f32; 2]>,
}

impl Edit {
    /// Gives an annotation another color.
    pub fn recolored(color: [u8; 3]) -> Self {
        Self {
            color: Some(color),
            ..Self::default()
        }
    }

    /// Replaces what somebody has written.
    pub fn rewritten(text: impl Into<Arc<str>>) -> Self {
        Self {
            text: Some(text.into()),
            ..Self::default()
        }
    }

    /// Moves a note, so that its top-left corner is there.
    pub fn moved(place: [f32; 2]) -> Self {
        Self {
            place: Some(place),
            ..Self::default()
        }
    }

    /// Returns what comes of this and then a `later` edit.
    #[must_use]
    pub fn then(&self, later: &Self) -> Self {
        Self {
            color: later.color.or(self.color),
            text: later.text.clone().or_else(|| self.text.clone()),
            place: later.place.or(self.place),
        }
    }
}

/// Something that is put on a page without changing its content.
#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
pub enum Annotation {
    /// Marks text.
    Markup(Markup),
    /// A sign on the page with a text behind it.
    Note(Note),
}

/// Areas that are filled with one color, all of them at once.
#[derive(Debug, Clone, PartialEq)]
pub struct Layer {
    pub shapes: Vec<Quad>,
    /// Red, green and blue.
    pub color: [u8; 3],
    /// Whether it multiplies its color with what is below, like a felt pen, instead of covering it.
    pub is_tint: bool,
}

impl Annotation {
    /// Returns the annotation as it is after `edit`. Markings of text stay where the text is.
    #[must_use]
    pub fn edited(&self, edit: &Edit) -> Self {
        let text = |old: &Arc<str>| edit.text.clone().unwrap_or_else(|| old.clone());
        match self {
            Self::Markup(markup) => Self::Markup(Markup {
                color: edit.color.unwrap_or(markup.color),
                text: text(&markup.text),
                ..markup.clone()
            }),
            Self::Note(note) => Self::Note(Note {
                place: edit.place.unwrap_or(note.place),
                size: note.size,
                color: edit.color.unwrap_or(note.color),
                text: text(&note.text),
            }),
        }
    }

    /// Returns red, green and blue.
    pub fn color(&self) -> [u8; 3] {
        match self {
            Self::Markup(markup) => markup.color,
            Self::Note(note) => note.color,
        }
    }

    /// Returns what somebody has written in it or about it; empty if that is nothing.
    pub fn text(&self) -> &Arc<str> {
        match self {
            Self::Markup(markup) => &markup.text,
            Self::Note(note) => &note.text,
        }
    }

    /// Returns what it looks like on a page that is turned clockwise by so many `quarter_turns`
    /// afterwards, from bottom to top. Drawn like this, it looks the same as in the file.
    ///
    /// Notes stand upright then. Markings go along with their text, whichever way that is.
    pub fn layers(&self, quarter_turns: u8) -> Vec<Layer> {
        match self {
            Self::Markup(markup) => vec![Layer {
                shapes: markup.shapes(),
                color: markup.color,
                is_tint: markup.kind == MarkupKind::Highlight,
            }],
            Self::Note(note) => note.layers(quarter_turns),
        }
    }

    /// Returns the left, top, right and bottom side of the area around it, or `None` if it is
    /// nowhere.
    pub fn bounds(&self) -> Option<[f32; 4]> {
        match self {
            Self::Markup(markup) => {
                let areas = markup.areas.iter().map(Quad::bounds);
                areas.reduce(|a, b| {
                    let [left, top] = [0, 1].map(|side| a[side].min(b[side]));
                    let [right, bottom] = [2, 3].map(|side| a[side].max(b[side]));
                    [left, top, right, bottom]
                })
            }
            Self::Note(note) => Some(note.area().bounds()),
        }
    }
}

/// A sign on the page, such as people stick on paper, with a text behind it.
#[derive(Debug, Clone, PartialEq)]
pub struct Note {
    /// Its top-left corner, in the coordinates of [`Quad`].
    pub place: [f32; 2],
    /// Its width and height.
    pub size: [f32; 2],
    /// Red, green and blue.
    pub color: [u8; 3],
    pub text: Arc<str>,
}

impl Note {
    /// Width and height of a new note in points.
    pub const SIZE: f32 = 20.0;
    /// Free space around the sheet, in shares of the size. Right at its sides, half of the outer
    /// pixels would be cut off.
    const MARGIN: f32 = 0.03;
    /// How thick the line around the sheet is, and how large the corner that is folded over.
    const LINE: f32 = 0.06;
    const FOLD: f32 = 0.3;
    /// How large each of the dots is, and how far it is from one to the next.
    const DOT: f32 = 0.11;
    const STEP: f32 = 0.22;

    /// Creates a note with its top-left corner at `place`.
    pub fn new(place: [f32; 2], color: [u8; 3], text: impl Into<Arc<str>>) -> Self {
        Self {
            place,
            size: [Self::SIZE; 2],
            color,
            text: text.into(),
        }
    }

    /// Returns the whole area of the sign.
    pub fn area(&self) -> Quad {
        let ([x, y], [width, height]) = (self.place, self.size);
        Quad::upright(x, y, x + width, y + height)
    }

    /// Returns the color of lines and dots, which can be told from the sheet on any color of that.
    pub fn line_color(color: [u8; 3]) -> [u8; 3] {
        color.map(|share| (f32::from(share) * 0.3).round() as u8)
    }

    /// A sheet of paper with a folded corner and three dots.
    ///
    /// Some programs keep such a sign upright on a page that is turned, and others turn it along
    /// with the page. That is why it has nothing that could look wrong on its side.
    fn layers(&self, quarter_turns: u8) -> Vec<Layer> {
        let area = self.area();
        // Against the turn of the page.
        let turned = |[x, y]: [f32; 2]| match quarter_turns % 4 {
            0 => area.point(x, y),
            1 => area.point(y, 1.0 - x),
            2 => area.point(1.0 - x, 1.0 - y),
            _ => area.point(1.0 - y, x),
        };
        let quad = |corners: [[f32; 2]; 4]| Quad(corners.map(turned));
        // The sheet without its lower right corner.
        let sheet = |inset: f32| {
            let (near, far) = (inset, 1.0 - inset);
            // Where the cut corner begins, so that the line along it is as thick as the others.
            let cut = 1.0 - Self::MARGIN - Self::FOLD - (inset - Self::MARGIN) * 0.414;
            vec![
                quad([[near, near], [far, near], [near, cut], [far, cut]]),
                quad([[near, cut], [far, cut], [near, far], [cut, far]]),
            ]
        };
        let inner = Self::MARGIN + Self::LINE;
        let (fold, far) = (1.0 - Self::MARGIN - Self::FOLD, 1.0 - Self::MARGIN);
        let corner = quad([[fold, fold], [far, fold], [fold, far], [fold, far]]);
        let dot = |nth: f32| {
            let (x, y) = (0.5 + nth * Self::STEP, 0.44);
            let half = Self::DOT / 2.0;
            let (left, right, top, bottom) = (x - half, x + half, y - half, y + half);
            quad([[left, top], [right, top], [left, bottom], [right, bottom]])
        };
        let line = Self::line_color(self.color);
        let layer = |shapes, color| Layer {
            shapes,
            color,
            is_tint: false,
        };
        vec![
            layer(sheet(Self::MARGIN), line),
            layer(sheet(inner), self.color),
            layer(vec![corner, dot(-1.0), dot(0.0), dot(1.0)], line),
        ]
    }
}

/// How text can be marked.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum MarkupKind {
    /// Like with a felt pen: the text shines through.
    Highlight,
    Underline,
    StrikeOut,
    /// Underlined with a wavy line. Other programs offer that; Blatt only knows how to draw it.
    Squiggly,
}

/// A marking of text.
#[derive(Debug, Clone)]
pub struct Markup {
    pub kind: MarkupKind,
    /// The marked text, usually with one area for each of its lines.
    pub areas: Arc<[Quad]>,
    /// Red, green and blue.
    pub color: [u8; 3],
    /// What somebody has written about it; empty if that is nothing.
    pub text: Arc<str>,
}

impl PartialEq for Markup {
    fn eq(&self, other: &Self) -> bool {
        // Whole documents can be marked, and most of the time both are the same list.
        let has_same_areas = || Arc::ptr_eq(&self.areas, &other.areas) || self.areas == other.areas;
        (self.kind, self.color) == (other.kind, other.color)
            && self.text == other.text
            && has_same_areas()
    }
}

impl Markup {
    /// Marks the text in these areas.
    pub fn new(kind: MarkupKind, areas: impl Into<Arc<[Quad]>>, color: [u8; 3]) -> Self {
        Self {
            kind,
            areas: areas.into(),
            color,
            text: Arc::default(),
        }
    }

    /// How thick lines are, in shares of the height of the text, which is about that of the font.
    const THICKNESS: f32 = 0.09;
    /// How far down the line below a text is, and the one through it.
    const BELOW: f32 = 0.87;
    const THROUGH: f32 = 0.52;
    /// The same for the upper turns of a wavy line, and how high and wide half a wave is.
    const WAVE_TOP: f32 = 0.82;
    const WAVE_HEIGHT: f32 = 0.08;
    const WAVE_WIDTH: f32 = 0.11;
    /// Most pieces of a wavy line, which only broken files have more of.
    const MOST_WAVES: f32 = 2000.0;

    /// Returns the areas that are colored: those of the text, or the lines below or through it.
    ///
    /// Drawn all at once, they look the same as the marking in the file.
    pub fn shapes(&self) -> Vec<Quad> {
        let line = |from: f32| {
            let lines = self.areas.iter();
            lines
                .map(|area| area.part([0.0, 1.0], [from, from + Self::THICKNESS]))
                .collect()
        };
        match self.kind {
            MarkupKind::Highlight => self.areas.to_vec(),
            MarkupKind::Underline => line(Self::BELOW),
            MarkupKind::StrikeOut => line(Self::THROUGH),
            MarkupKind::Squiggly => self.areas.iter().flat_map(Self::waves).collect(),
        }
    }

    fn waves(area: &Quad) -> impl Iterator<Item = Quad> + use<> {
        let [top_left, top_right, bottom_left, _] = area.0;
        let length = |a: [f32; 2], b: [f32; 2]| (a[0] - b[0]).hypot(a[1] - b[1]);
        let (width, height) = (length(top_left, top_right), length(top_left, bottom_left));
        let count = (width / (height * Self::WAVE_WIDTH)).ceil();
        let count = if count.is_finite() { count } else { 1.0 };
        let count = count.clamp(1.0, Self::MOST_WAVES);
        let area = *area;
        (0..count as u32).map(move |nth| {
            let (start, end) = (nth as f32 / count, (nth + 1) as f32 / count);
            let (high, low) = (Self::WAVE_TOP, Self::WAVE_TOP + Self::WAVE_HEIGHT);
            let (from, to) = match nth % 2 {
                0 => (low, high),
                _ => (high, low),
            };
            let at = |x, y| area.point(x, y);
            Quad([
                at(start, from),
                at(end, to),
                at(start, from + Self::THICKNESS),
                at(end, to + Self::THICKNESS),
            ])
        })
    }
}

/// An area of a page that can be tilted, such as a line of text.
///
/// The corners are those that somebody sees who reads the text: top left, top right, bottom left,
/// bottom right. Each is x and y in points from the top-left corner of the page, with y pointing
/// down.
///
/// That is where the opened file shows it: in the crop box after `/Rotate`. `blatt-text` and
/// `blatt-render` use the same coordinates. The quarter turns of the changes turn an annotation
/// together with its page and do not count here.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Quad(pub [[f32; 2]; 4]);

impl Quad {
    /// Returns the area between these sides, for text that is not tilted.
    pub fn upright(x0: f32, y0: f32, x1: f32, y1: f32) -> Self {
        Self([[x0, y0], [x1, y0], [x0, y1], [x1, y1]])
    }

    /// Returns the left, top, right and bottom side of the upright area around this one.
    pub fn bounds(&self) -> [f32; 4] {
        let start = [f32::MAX, f32::MAX, f32::MIN, f32::MIN];
        self.0.iter().fold(start, |[x0, y0, x1, y1], &[x, y]| {
            [x0.min(x), y0.min(y), x1.max(x), y1.max(y)]
        })
    }

    /// Returns whether the point is inside, or on the edge.
    pub fn contains(&self, x: f32, y: f32) -> bool {
        let [top_left, top_right, bottom_left, bottom_right] = self.0;
        let around = [top_left, top_right, bottom_right, bottom_left];
        // On which side of each edge the point is, for whoever goes around.
        let sides = (0..4).map(|i| {
            let (a, b) = (around[i], around[(i + 1) % 4]);
            (b[0] - a[0]) * (y - a[1]) - (b[1] - a[1]) * (x - a[0])
        });
        let (mut left, mut right) = (false, false);
        for side in sides {
            left |= side < 0.0;
            right |= side > 0.0;
        }
        left != right
    }

    /// Returns a point of the area, `across` telling how far from the left it is and `down` how
    /// far from the top, both from 0 to 1.
    fn point(&self, across: f32, down: f32) -> [f32; 2] {
        let [top_left, top_right, bottom_left, bottom_right] = self.0;
        let between = |a: [f32; 2], b: [f32; 2], share: f32| {
            [a[0] + (b[0] - a[0]) * share, a[1] + (b[1] - a[1]) * share]
        };
        between(
            between(top_left, top_right, across),
            between(bottom_left, bottom_right, across),
            down,
        )
    }

    fn part(&self, across: [f32; 2], down: [f32; 2]) -> Self {
        let at = |x: usize, y: usize| self.point(across[x], down[y]);
        Self([at(0, 0), at(1, 0), at(0, 1), at(1, 1)])
    }

    /// Returns whether something can be seen of the area.
    pub(crate) fn is_area(&self) -> bool {
        let [top_left, top_right, bottom_left, _] = self.0;
        let [across, down] =
            [top_right, bottom_left].map(|to| [to[0] - top_left[0], to[1] - top_left[1]]);
        let size = across[0] * down[1] - across[1] * down[0];
        self.0.as_flattened().iter().all(|side| side.is_finite()) && size.is_finite() && size != 0.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A line of text that runs down to the right: 100 long and 10 high.
    fn tilted() -> Quad {
        let (along, down) = ([80.0, 60.0], [-6.0, 8.0]);
        let at = |x: f32, y: f32| {
            let part = |i: usize| 50.0 + along[i] * x + down[i] * y;
            [part(0), part(1)]
        };
        Quad([at(0.0, 0.0), at(1.0, 0.0), at(0.0, 1.0), at(1.0, 1.0)])
    }

    #[test]
    fn a_tilted_area_contains_only_what_is_inside() {
        let quad = tilted();
        assert_eq!(quad.bounds(), [44.0, 50.0, 130.0, 118.0]);
        assert!(quad.contains(87.0, 84.0) && quad.contains(50.0, 50.0));
        // Inside of the bounds, but beside the text.
        assert!(!quad.contains(120.0, 60.0) && !quad.contains(50.0, 110.0));
        let upright = Quad::upright(1.0, 2.0, 5.0, 4.0);
        assert!(upright.contains(3.0, 3.0) && !upright.contains(3.0, 5.0));
        assert!(!upright.contains(0.0, 3.0));
    }

    #[test]
    fn lines_go_along_with_the_text() {
        let shapes = |kind| Markup::new(kind, [tilted()], [0; 3]).shapes();
        assert_eq!(shapes(MarkupKind::Highlight), [tilted()]);
        for (kind, down) in [
            (MarkupKind::Underline, 0.915),
            (MarkupKind::StrikeOut, 0.565),
        ] {
            let [line] = shapes(kind)[..] else {
                panic!("one line of text has one line");
            };
            for across in [0.01, 0.5, 0.99] {
                let [x, y] = tilted().point(across, down);
                assert!(line.contains(x, y), "{kind:?}");
                let [x, y] = tilted().point(across, down - 0.06);
                assert!(!line.contains(x, y), "{kind:?}");
            }
        }
        // 100 by 10 are 91 halves of a wave, one beside the other.
        let waves = shapes(MarkupKind::Squiggly);
        assert_eq!(waves.len(), 91);
        assert!(waves.windows(2).all(|w| w[0].0[1] == w[1].0[0]));
    }

    #[test]
    fn nothing_can_be_seen_of_an_area_without_size() {
        assert!(tilted().is_area());
        for quad in [
            Quad::upright(1.0, 2.0, 1.0, 4.0),
            Quad::upright(1.0, 2.0, 3.0, 2.0),
            Quad::upright(1.0, 2.0, f32::NAN, 4.0),
            Quad::upright(1.0, 2.0, f32::INFINITY, 4.0),
        ] {
            assert!(!quad.is_area(), "{quad:?}");
        }
    }

    #[test]
    fn a_note_stays_within_its_area() {
        let note = Note::new([30.0, 40.0], [255, 230, 51], "");
        assert_eq!(note.area().bounds(), [30.0, 40.0, 50.0, 60.0]);
        let note = Annotation::Note(note);
        for layer in (0..4).flat_map(|turns| note.layers(turns)) {
            assert!(!layer.is_tint && !layer.shapes.is_empty());
            for shape in layer.shapes {
                let [x0, y0, x1, y1] = shape.bounds();
                assert!(
                    x0 > 30.0 && y0 > 40.0 && x1 < 50.0 && y1 < 60.0,
                    "{shape:?}"
                );
                assert!(shape.is_area(), "{shape:?}");
            }
        }
    }

    #[test]
    fn the_lower_right_corner_of_a_note_is_folded() {
        let note = Annotation::Note(Note::new([0.0, 0.0], [200; 3], ""));
        let layers = note.layers(0);
        let [line, sheet, signs] = &layers[..] else {
            panic!("three layers");
        };
        let is_in = |layer: &Layer, x, y| layer.shapes.iter().any(|shape| shape.contains(x, y));
        for (x, y, expected) in [
            // The line around it, the sheet, a dot, the fold, and what is missing below that.
            (1.0, 10.0, [true, false, false]),
            (4.0, 15.0, [true, true, false]),
            (10.0, 8.8, [true, true, true]),
            (14.0, 14.5, [true, true, true]),
            (18.5, 18.5, [false, false, false]),
        ] {
            let found = [line, sheet, signs].map(|layer| is_in(layer, x, y));
            assert_eq!(found, expected, "({x}, {y})");
        }
        assert_eq!(line.color, [60; 3]);
        // On a page that is turned to the right, that corner is at the top right before.
        for (turns, corner) in [(1, [18.5, 1.5]), (2, [1.5, 1.5]), (3, [1.5, 18.5])] {
            let layers = note.layers(turns);
            let is_cut = |[x, y]: [f32; 2]| !is_in(&layers[0], x, y);
            let corners = [[1.5, 1.5], [18.5, 1.5], [1.5, 18.5], [18.5, 18.5]];
            let cut: Vec<_> = corners
                .into_iter()
                .filter(|corner| is_cut(*corner))
                .collect();
            assert_eq!(cut, [corner], "{turns}");
        }
    }

    #[test]
    fn edits_come_one_after_the_other() {
        let first = Edit::recolored([1, 2, 3]).then(&Edit::rewritten("one"));
        let both = first.then(&Edit::rewritten("two"));
        assert_eq!(both.color, Some([1, 2, 3]));
        assert_eq!(both.text.as_deref(), Some("two"));
        let both = both.then(&Edit::moved([5.0, 6.0]));
        let note = Annotation::Note(Note::new([0.0, 0.0], [9; 3], "old"));
        let expected = Annotation::Note(Note::new([5.0, 6.0], [1, 2, 3], "two"));
        assert_eq!(note.edited(&both), expected);
        assert_eq!(note.edited(&Edit::default()), note);
        // A marking has its place from the text.
        let markup = Annotation::Markup(Markup::new(MarkupKind::Underline, [tilted()], [9; 3]));
        let moved = markup.edited(&Edit::moved([5.0, 6.0]));
        assert_eq!(moved, markup);
        assert_eq!(moved.bounds(), Some([44.0, 50.0, 130.0, 118.0]));
    }
}
