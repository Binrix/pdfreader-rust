//! The text of a page in the form that a search reads, small enough to keep.

use std::iter;
use std::mem::size_of_val;
use std::ops::Range;

use crate::Rect;
use crate::layout::PageText;
use crate::search::{BREAK, Folded, OPTIONAL_HYPHEN, SearchQuery};

/// Longest piece of a line in points, unless a single character is longer.
///
/// Positions are stored in steps of at most 1/128 point, on pages of any size.
/// Rounding moves them by half a step, a quarter of a pixel at 64 pixels per point.
const MAX_LENGTH: f32 = 512.0;
const STEPS: f32 = u16::MAX as f32;
const TOLERANCE: f32 = MAX_LENGTH / STEPS / 2.0;

/// The text of a page, reduced to what a search needs.
///
/// It takes about a tenth of the memory of the [`PageText`] it is made from, so a
/// viewer can keep it for the next search instead of reading the page again.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct SearchText {
    text: Box<str>,
    /// Where each character starts and ends within its piece. Breaks have no entry.
    extents: Box<[[u16; 2]]>,
    pieces: Box<[Piece]>,
    has_words: bool,
    is_mostly_unknown: bool,
}

/// Neighbouring characters on a line with the same top and bottom or, where
/// text runs up or down the page, the same left and right.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Piece {
    /// Index of the first character in [`SearchText::extents`].
    start: u32,
    begins_line: bool,
    /// Extents are along y instead of x.
    along_y: bool,
    origin: f32,
    step: f32,
    /// Both ends in the other direction.
    across: [f32; 2],
}

impl SearchText {
    /// Reduces `page` to what a search needs.
    pub fn new(page: &PageText) -> Self {
        Self::pack(page, &Folded::new(page))
    }

    pub(crate) fn pack(page: &PageText, folded: &Folded) -> Self {
        let boxes = |range: Range<usize>, along_y: bool| {
            let boxes = folded.chars[range]
                .iter()
                .map(|&c| page.chars[c as usize].bbox);
            boxes.map(move |b| if along_y { transpose(b) } else { b })
        };
        let mut extents = Vec::with_capacity(folded.chars.len());
        let mut pieces = Vec::with_capacity(page.lines.len());
        for (l, &line_start) in folded.line_starts.iter().enumerate() {
            let line_start = line_start as usize;
            let next_line = folded.line_starts.get(l + 1);
            let line_end = next_line.map_or(folded.chars.len(), |&start| start as usize);
            let mut start = line_start;
            while start < line_end {
                let mut along_y = false;
                let mut span = Span::of_first(boxes(start..line_end, along_y));
                if span.len == 1 {
                    along_y = true;
                    span = Span::of_first(boxes(start..line_end, along_y));
                }
                let origin = span.x[0];
                let length = span.x[1] - origin;
                pieces.push(Piece {
                    start: start as u32,
                    begins_line: start == line_start,
                    along_y,
                    origin,
                    step: length / STEPS,
                    across: span.y,
                });
                let scale = STEPS / length;
                // Adding a half rounds; `f32::round` is a function call on older processors.
                let step = |x: f32| ((x - origin) * scale + 0.5) as u16;
                let end = start + span.len;
                extents.extend(boxes(start..end, along_y).map(|b| [step(b.x0), step(b.x1)]));
                start = end;
            }
        }
        Self {
            text: folded.text.as_str().into(),
            extents: extents.into(),
            pieces: pieces.into(),
            has_words: !page.words.is_empty(),
            is_mostly_unknown: page.is_mostly_unknown(),
        }
    }

    /// Returns all non-overlapping matches of `query`, in text order.
    ///
    /// These are the matches of [`PageText::find`].
    pub fn find<'a>(&'a self, query: &'a SearchQuery) -> impl Iterator<Item = TextMatch<'a>> {
        let text = self.text.as_bytes();
        let (mut at, mut index) = (0, 0);
        iter::from_fn(move || {
            let found = next_match(text, at, query.needle.as_bytes())?;
            let start = index + count_chars(&text[at..found.start]);
            index = start + count_chars(&text[found.clone()]);
            at = found.end;
            Some(TextMatch {
                text: self,
                chars: start..index,
            })
        })
    }

    /// Returns whether the page has any text; see [`PageText::words`].
    pub fn has_words(&self) -> bool {
        self.has_words
    }

    /// Returns the same as [`PageText::is_mostly_unknown`].
    pub fn is_mostly_unknown(&self) -> bool {
        self.is_mostly_unknown
    }

    /// Returns the memory this takes, in bytes.
    pub fn size(&self) -> usize {
        size_of_val(self)
            + size_of_val(&*self.text)
            + size_of_val(&*self.extents)
            + size_of_val(&*self.pieces)
    }

    /// Returns the area of those `chars` that belong to a piece, or `None` if none do.
    fn area_in(&self, piece: usize, chars: &Range<usize>) -> Option<Rect> {
        let next = self.pieces.get(piece + 1);
        let end = next.map_or(self.extents.len(), |next| next.start as usize);
        let piece = self.pieces.get(piece)?;
        let range = chars.start.max(piece.start as usize)..chars.end.min(end);
        let extents = self.extents.get(range)?.iter().copied();
        let [start, end] = extents.reduce(|a, b| [a[0].min(b[0]), a[1].max(b[1])])?;
        Some(piece.area([start, end]))
    }
}

/// One occurrence of a [`SearchQuery`] in a [`SearchText`].
#[derive(Debug, Clone)]
pub struct TextMatch<'a> {
    text: &'a SearchText,
    /// Counts the characters without breaks.
    pub(crate) chars: Range<usize>,
}

impl<'a> TextMatch<'a> {
    /// Returns one rectangle per line covering the match, ready to draw as a highlight.
    pub fn rects(self) -> impl Iterator<Item = Rect> + use<'a> {
        let Self { text, chars } = self;
        let after = text
            .pieces
            .partition_point(|p| p.start as usize <= chars.start);
        let mut next = after.saturating_sub(1);
        iter::from_fn(move || {
            let mut area = text.area_in(next, &chars)?;
            next += 1;
            while let Some(piece) = text.pieces.get(next)
                && !piece.begins_line
                && let Some(more) = text.area_in(next, &chars)
            {
                area = area.union(more);
                next += 1;
            }
            Some(area)
        })
    }
}

impl Piece {
    fn area(&self, extent: [u16; 2]) -> Rect {
        let [x0, x1] = extent.map(|v| self.origin + f32::from(v) * self.step);
        let [y0, y1] = self.across;
        let area = Rect { x0, y0, x1, y1 };
        if self.along_y { transpose(area) } else { area }
    }
}

fn transpose(r: Rect) -> Rect {
    Rect {
        x0: r.y0,
        y0: r.x0,
        x1: r.y1,
        y1: r.x1,
    }
}

/// Characters that fit into one piece along x.
struct Span {
    len: usize,
    x: [f32; 2],
    y: [f32; 2],
}

impl Span {
    /// Takes in as many of `boxes` as fit together, starting with the first.
    fn of_first(mut boxes: impl Iterator<Item = Rect>) -> Self {
        let first = boxes.next().unwrap_or_default();
        let mut out = Self {
            len: 1,
            x: [first.x0, first.x1],
            y: [first.y0, first.y1],
        };
        let close = |a: f32, b: f32| (a - b).abs() <= TOLERANCE;
        for b in boxes {
            let x = [out.x[0].min(b.x0), out.x[1].max(b.x1)];
            let fits = close(b.y0, first.y0) && close(b.y1, first.y1) && x[1] - x[0] <= MAX_LENGTH;
            if !fits {
                break;
            }
            out.x = x;
            out.len += 1;
        }
        out
    }
}

/// Returns the bytes of the first match in `text` from `from` on.
fn next_match(text: &[u8], from: usize, needle: &[u8]) -> Option<Range<usize>> {
    let &first = needle.first()?;
    let mut at = from;
    loop {
        // A match never begins with a hyphen that it skips.
        at += if first == b'-' {
            let hyphen = |&b: &u8| b == b'-' || b == OPTIONAL_HYPHEN_BYTES[0];
            text.get(at..)?.iter().position(hyphen)?
        } else {
            text.get(at..)?.iter().position(|&b| b == first)?
        };
        if (first == b'-' || !is_optional_hyphen(text, at))
            && let Some(end) = match_end(text, at, needle)
        {
            return Some(at..end);
        }
        at += 1;
    }
}

/// Returns where `needle` ends if it matches at `start`.
fn match_end(text: &[u8], start: usize, needle: &[u8]) -> Option<usize> {
    let mut at = start;
    let mut rest = needle;
    while let [next, after @ ..] = rest {
        if is_optional_hyphen(text, at) {
            at += OPTIONAL_HYPHEN_BYTES.len();
            if *next == b'-' {
                rest = after;
            }
        } else if text.get(at) == Some(next) {
            at += 1;
            rest = after;
        } else {
            return None;
        }
    }
    Some(at)
}

const OPTIONAL_HYPHEN_BYTES: [u8; 2] = {
    let mut bytes = [0; 2];
    OPTIONAL_HYPHEN.encode_utf8(&mut bytes);
    bytes
};

fn is_optional_hyphen(text: &[u8], at: usize) -> bool {
    text.get(at) == Some(&OPTIONAL_HYPHEN_BYTES[0])
        && text.get(at + 1) == Some(&OPTIONAL_HYPHEN_BYTES[1])
}

/// Counts the characters in UTF-8 `text`, without breaks.
fn count_chars(text: &[u8]) -> usize {
    let is_continuation = |b: u8| b & 0b1100_0000 == 0b1000_0000;
    text.iter()
        .filter(|&&b| b != BREAK as u8 && !is_continuation(b))
        .count()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Point;
    use crate::layout::tests::page;

    /// Searches the kept text and checks the result against the page itself.
    fn found(page: &PageText, query: &str) -> Vec<Vec<Rect>> {
        let query = SearchQuery::new(query).unwrap();
        let kept: Vec<Vec<Rect>> = SearchText::new(page)
            .find(&query)
            .map(|m| m.rects().collect())
            .collect();
        let matches = page.find(&query);
        assert_eq!(matches.len(), kept.len());
        for (m, kept) in matches.iter().zip(&kept) {
            assert_eq!(&m.rects, kept);
            let exact = page.rects(m.chars.clone());
            assert_eq!(exact.len(), kept.len());
            for (a, b) in exact.iter().zip(kept) {
                assert!(distance(*a, *b) <= 1.0 / 250.0, "{a:?} became {b:?}");
            }
        }
        kept
    }

    fn distance(a: Rect, b: Rect) -> f32 {
        let sides = [a.x0 - b.x0, a.y0 - b.y0, a.x1 - b.x1, a.y1 - b.y1];
        sides.into_iter().map(f32::abs).fold(0.0, f32::max)
    }

    /// Moves every character by its own distance and groups the page anew.
    fn moved(lines: &[&str], by: impl Fn(usize) -> (f32, f32)) -> PageText {
        let mut p = page(lines);
        for (i, c) in p.chars.iter_mut().enumerate() {
            let (dx, dy) = by(i);
            c.origin = Point {
                x: c.origin.x + dx,
                y: c.origin.y + dy,
            };
            c.bbox = Rect {
                x0: c.bbox.x0 + dx,
                y0: c.bbox.y0 + dy,
                x1: c.bbox.x1 + dx,
                y1: c.bbox.y1 + dy,
            };
        }
        PageText::new(p.width, p.height, p.chars, p.runs)
    }

    #[test]
    fn every_passage_of_a_page_is_found_where_it_is() {
        let p = page(&[
            "Silben-",
            "trennung: 1914\u{2013}",
            "1918, \u{a7}\u{a0}5 und so\u{AD}fort",
            "das 縦書",
            "きの \u{20000}\u{20001} İx foo\u{200B}bar",
        ]);
        let text: Vec<char> = p.text().chars().collect();
        for start in 0..text.len() {
            for end in start + 1..=text.len() {
                let passage: String = text[start..end].iter().collect();
                let typed = passage.replace("-\n", "");
                for query in [&passage, &typed] {
                    if SearchQuery::new(query).is_some() {
                        found(&p, query);
                    }
                }
            }
        }
        assert_eq!(found(&p, "SILBENTRENNUNG").len(), 1);
        assert_eq!(found(&p, "1914-1918").len(), 1);
        assert_eq!(found(&p, "縦書き").len(), 1);
        assert_eq!(found(&p, "\u{20001}").len(), 1);
    }

    #[test]
    fn only_a_hyphen_matches_the_hyphen_at_a_line_end() {
        // In UTF-8 all of these begin with the same byte as the optional hyphen.
        let p = page(&["a-", "\u{b5}m \u{a7}7 \u{b0}C"]);
        for query in ["\u{b5}m", "\u{a7}7", "\u{b0}c"] {
            let found = found(&p, query);
            assert_eq!(found.len(), 1, "{query}");
            assert_eq!(found[0].len(), 1, "{query}");
        }
        assert_eq!(found(&p, "-")[0].len(), 1);
    }

    #[test]
    fn raised_characters_stay_part_of_the_line() {
        let p = moved(&["E = mc2 holds"], |i| {
            (0.0, if i == 6 { -3.5 } else { 0.0 })
        });
        let found = found(&p, "mc2 holds");
        assert_eq!(found[0].len(), 1);
        assert_eq!((found[0][0].y0, found[0][0].y1), (8.5, 22.0));
    }

    #[test]
    fn text_in_any_direction_keeps_its_place() {
        for step in [(-5.0, 5.0), (-5.0, -5.0), (0.0, 5.0), (0.0, 1.0)] {
            let mut p = moved(&["watermark"], |i| (step.0 * i as f32, step.1 * i as f32));
            let (dx, dy) = (step.0 + 5.0, step.1);
            let length = f32::hypot(dx, dy);
            p.runs[0].direction = (dx / length, dy / length);
            p.chars.iter_mut().for_each(|c| c.advance = length);
            let p = PageText::new(p.width, p.height, p.chars, p.runs);
            assert_eq!(found(&p, "termark")[0].len(), 1, "{step:?}");
        }
    }

    #[test]
    fn positions_stay_exact_on_huge_pages() {
        // Every character is 300 points after the last one, on a sheet 200 inches wide.
        let p = moved(
            &["a wide sheet of paper with a line across all of it"],
            |i| (295.123 * i as f32, 0.0),
        );
        found(&p, "sheet of paper");
        found(&p, "it");
        let mut p = page(&["BIG"]);
        for (i, c) in p.chars.iter_mut().enumerate() {
            c.bbox.x0 = 2000.3 * i as f32;
            c.bbox.x1 = 2000.3 * (i + 1) as f32;
        }
        let kept = SearchText::new(&p);
        let query = SearchQuery::new("g").unwrap();
        let rects: Vec<Rect> = kept.find(&query).flat_map(TextMatch::rects).collect();
        assert!(distance(rects[0], p.chars[2].bbox) < 0.02);
    }

    #[test]
    fn what_else_a_search_asks_for_is_kept() {
        for lines in [&[][..], &["text"], &["\u{FFFD}\u{FFFD}"], &["\u{200B}"]] {
            let p = page(lines);
            let kept = SearchText::new(&p);
            assert_eq!(kept.has_words(), !p.words.is_empty(), "{lines:?}");
            assert_eq!(kept.is_mostly_unknown(), p.is_mostly_unknown(), "{lines:?}");
        }
        assert!(!SearchText::default().has_words());
    }

    #[test]
    fn ordinary_text_takes_little_memory() {
        let line = "an ordinary line of text on an ordinary page, nothing special about it";
        let p = page(&[line; 50]);
        let size = SearchText::new(&p).size();
        assert!(size < 6 * p.chars.len(), "{size} bytes");
    }
}
