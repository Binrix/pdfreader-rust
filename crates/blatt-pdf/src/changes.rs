//! What can be changed in a file.

use std::collections::BTreeMap;
use std::sync::Arc;

/// Everything that is to be different from the file as it was opened.
///
/// Changes do not build on each other: both ways of writing start from the opened file and need
/// the whole list every time.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Changes {
    /// All pages of the new file in their order. Pages that are missing here are left out.
    pub pages: Vec<Page>,
}

impl Changes {
    /// Returns the changes that leave a file with `page_count` pages as it is.
    pub fn none(page_count: usize) -> Self {
        Self {
            pages: (0..page_count).map(Page::new).collect(),
        }
    }

    /// Returns whether an annotation that is in the opened file is not to be in the new one.
    pub(crate) fn has_deleted_annotations(&self) -> bool {
        let revised = self.pages.iter().flat_map(|page| page.revised.values());
        revised.into_iter().any(|r| *r == Revised::Deleted)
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
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum Revised {
    /// It gets another color: red, green and blue. All else that it says stays.
    Recolored([u8; 3]),
    /// It goes, and with it [its whole group](crate::Existing::group).
    Deleted,
}

/// Something that is put on a page without changing its content.
#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
pub enum Annotation {
    /// Marks text.
    Markup(Markup),
}

impl Annotation {
    /// Returns the same annotation in another color.
    #[must_use]
    pub fn in_color(&self, color: [u8; 3]) -> Self {
        match self {
            Self::Markup(markup) => Self::Markup(Markup {
                color,
                ..markup.clone()
            }),
        }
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
}

impl PartialEq for Markup {
    fn eq(&self, other: &Self) -> bool {
        // Whole documents can be marked, and most of the time both are the same list.
        let has_same_areas = || Arc::ptr_eq(&self.areas, &other.areas) || self.areas == other.areas;
        (self.kind, self.color) == (other.kind, other.color) && has_same_areas()
    }
}

impl Markup {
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
        let shapes = |kind| {
            let areas = [tilted()].into();
            let color = [0; 3];
            Markup { kind, areas, color }.shapes()
        };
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
}
