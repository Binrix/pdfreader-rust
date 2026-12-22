//! Collects positioned characters from hayro's glyph runs.

use hayro_interpret::font::{Glyph, GlyphRun, PositionedGlyph};
use hayro_interpret::hayro_cmap::{BfString, WritingMode};
use hayro_interpret::kurbo::{BezPath, Rect as KurboRect};
use hayro_interpret::{
    BlendMode, ClipPath, Device, DrawMode, DrawProps, Image, ImageDrawProps, SoftMask,
};

use crate::layout::{TextChar, TextRun};
use crate::search::expand_ligature;
use crate::{Point, Rect};

// hayro hands out glyph transforms for 1000 units per em. The font's real
// ascent and descent are not exposed, so boxes use typical Latin values.
const UNITS_PER_EM: f64 = 1000.0;
const ASCENT: f64 = 800.0;
const DESCENT: f64 = -200.0;
// Used when a font has no width for a glyph, which happens with broken widths arrays.
const FALLBACK_ADVANCE: f64 = 500.0;

/// A [`Device`] that ignores all drawing and records the text.
#[derive(Default)]
pub(crate) struct Collector {
    pub chars: Vec<TextChar>,
    pub runs: Vec<TextRun>,
    // Fill-and-stroke text arrives as two identical runs; place and length of the last one
    // tell cheaply when the text itself needs a comparison.
    last_run: Option<([f64; 6], usize)>,
}

impl Collector {
    fn push_run(&mut self, run: &GlyphRun<'_, '_>, props: &DrawProps<'_>, visible: bool) {
        let glyphs = run.glyphs();
        let Some(first) = glyphs.first() else {
            return;
        };
        let key = (
            (props.transform * first.transform()).as_coeffs(),
            glyphs.len(),
        );
        if self.last_run == Some(key) && self.repeats_last_run(glyphs) {
            return;
        }
        self.last_run = Some(key);

        let vertical = run.writing_mode() == WritingMode::Vertical;
        let run_index = u32::try_from(self.runs.len()).unwrap_or(u32::MAX);
        let start = self.chars.len();
        let mut bbox: Option<Rect> = None;
        let mut font_size = 0.0;
        let mut direction = (1.0, 0.0);

        for glyph in glyphs {
            let [a, b, c, d, e, f] = (props.transform * glyph.transform()).as_coeffs();
            let width = match &**glyph {
                Glyph::Outline(g) => g.advance_width(),
                Glyph::Type3(g) => g.advance_width(),
            }
            .map(f64::from)
            .filter(|w| w.is_finite() && *w > 0.0)
            .unwrap_or(FALLBACK_ADVANCE);
            let at = |u: f64, v: f64| Point {
                x: (e + u * a + v * c) as f32,
                y: (f + u * b + v * d) as f32,
            };

            font_size = (UNITS_PER_EM * c.hypot(d)) as f32;
            // Vertical fonts advance downwards by one em in the default metrics,
            // starting from the top centre of the glyph.
            let (origin, along, advance) = if vertical {
                (
                    at(width / 2.0, ASCENT),
                    (-c, -d),
                    (UNITS_PER_EM * c.hypot(d)) as f32,
                )
            } else {
                (at(0.0, 0.0), (a, b), (width * a.hypot(b)) as f32)
            };
            let len = along.0.hypot(along.1);
            if len > 0.0 {
                direction = ((along.0 / len) as f32, (along.1 / len) as f32);
            }

            let text = text_of(glyph);
            let n = text.len().max(1) as f64;
            for (i, &ch) in text.iter().enumerate() {
                // Ligatures expand to several characters that share the glyph's box evenly.
                let (u0, u1) = (width * i as f64 / n, width * (i + 1) as f64 / n);
                let piece = Rect::from_points([
                    at(u0, DESCENT),
                    at(u1, DESCENT),
                    at(u1, ASCENT),
                    at(u0, ASCENT),
                ])
                .unwrap_or_default();
                let piece_origin = if vertical || i == 0 {
                    origin
                } else {
                    at(u0, 0.0)
                };
                bbox = Some(bbox.map_or(piece, |r| r.union(piece)));
                self.chars.push(TextChar {
                    c: ch,
                    run: run_index,
                    bbox: piece,
                    origin: piece_origin,
                    advance: advance / n as f32,
                });
            }
        }

        if let Some(bbox) = bbox {
            self.runs.push(TextRun {
                chars: start..self.chars.len(),
                bbox,
                font_size,
                direction,
                vertical,
                visible,
            });
        }
    }

    /// Returns whether `glyphs` show the same text as the last run.
    ///
    /// Forms print one text over another, such as a value over a line of underscores.
    fn repeats_last_run(&self, glyphs: &[PositionedGlyph<'_>]) -> bool {
        let last = self.runs.last().map_or(0..0, |run| run.chars.clone());
        let last = self.chars[last].iter().map(|c| c.c);
        glyphs.iter().flat_map(|glyph| text_of(glyph)).eq(last)
    }
}

/// Returns the characters that `glyph` stands for.
fn text_of(glyph: &Glyph<'_>) -> Vec<char> {
    unicode(glyph.as_unicode().or_else(|| blank(glyph)))
}

/// Returns a space for a glyph that draws nothing.
///
/// Some producers leave the space out of an otherwise complete `ToUnicode`
/// table; as an unknown character it would glue the words around it together.
fn blank(glyph: &Glyph<'_>) -> Option<BfString> {
    match glyph {
        Glyph::Outline(g) if g.outline().elements().is_empty() => Some(BfString::Char(' ')),
        _ => None,
    }
}

/// Returns the characters of a glyph, with ligatures expanded and U+FFFD for unknown glyphs.
fn unicode(text: Option<BfString>) -> Vec<char> {
    let mut out = Vec::with_capacity(1);
    let mut push = |c: char| match c {
        '\t' | '\n' | '\r' => out.push(' '),
        // Search and copy should not depend on whether the font used a ligature glyph.
        c => out.extend(expand_ligature(c)),
    };
    match text {
        Some(BfString::Char(c)) => push(c),
        Some(BfString::String(s)) => s.chars().for_each(push),
        None => push('\u{FFFD}'),
    }
    out
}

impl<'a> Device<'a> for Collector {
    fn draw_path(&mut self, _: &BezPath, _: DrawProps<'a>, _: &DrawMode) {}

    fn push_clip_path(&mut self, _: &ClipPath) {}

    fn push_clip_rect(&mut self, _: &KurboRect) {}

    fn push_transparency_group(
        &mut self,
        _: f32,
        _: Option<SoftMask<'a>>,
        _: BlendMode,
        _: bool,
        _: bool,
    ) {
    }

    fn draw_glyph_run(&mut self, run: &GlyphRun<'_, 'a>, props: DrawProps<'a>, mode: &DrawMode) {
        // Invisible text is what OCR layers of scans use, so it must stay searchable.
        let visible = !matches!(mode, DrawMode::Invisible);
        self.push_run(run, &props, visible);
    }

    fn draw_image(&mut self, _: Image<'a, '_>, _: ImageDrawProps<'a>) {}

    fn pop_clip(&mut self) {}

    fn pop_transparency_group(&mut self) {}

    fn draw_rect(&mut self, _: &KurboRect, _: DrawProps<'a>, _: &DrawMode) {}
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn expands_ligatures_and_marks_unknown_glyphs() {
        assert_eq!(unicode(Some(BfString::Char('\u{FB03}'))), ['f', 'f', 'i']);
        assert_eq!(unicode(Some(BfString::String("fl".into()))), ['f', 'l']);
        assert_eq!(unicode(Some(BfString::Char('\t'))), [' ']);
        assert_eq!(unicode(None), ['\u{FFFD}']);
    }
}
