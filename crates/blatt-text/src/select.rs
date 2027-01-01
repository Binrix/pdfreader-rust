//! Finding, marking and copying passages of a page, as selecting with a mouse needs it.
//!
//! A passage is a range in [`PageText::chars`]. Both of its ends lie between
//! two characters, so that a selection can begin and end anywhere.

use std::mem::size_of_val;
use std::ops::Range;

use crate::layout::{PageText, TextChar, is_cjk};
use crate::search::SOFT_HYPHEN;
use crate::{Point, Rect};

/// Lines whose direction is this close to an axis are treated as parallel to it.
const PARALLEL: f32 = 0.9999;
/// Lines of a block differ in direction by less than about 8 degrees.
const SAME_DIRECTION: f32 = 0.99;
/// Lines of a block are at most this many line heights apart, enough for double spacing.
const BLOCK_GAP: f32 = 1.5;
/// Lines of a block differ in height at most by this factor. A heading over
/// two columns would otherwise make one block of itself and the first column.
const BLOCK_HEIGHT: f32 = 1.2;
/// Tilted text is marked in pieces at most this many times as tall as a character.
const PIECE_HEIGHT: f32 = 1.5;
/// Overlaps recorded per line. Only broken pages have more, and there they may show.
const OVERLAPS_PER_LINE: usize = 16;

/// The text of a page, prepared for selecting parts of it.
#[derive(Debug, Clone, Default)]
pub struct SelectableText {
    page: PageText,
    /// Where each of the page's lines is.
    lines: Vec<Place>,
    blocks: Vec<Block>,
    /// Pairs of lines whose boxes overlap, the later one first; in ascending order.
    overlaps: Vec<[u32; 2]>,
}

/// The text of a passage as it goes to the clipboard.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Excerpt {
    /// One line for each line on the page, with a blank between words.
    pub text: String,
    /// Number of characters without blanks.
    pub chars: usize,
    /// How many of them the font gives no meaning.
    pub unknown: usize,
}

/// An area in the frame of reference of a line: along its direction and across it.
#[derive(Debug, Clone, Copy)]
struct Place {
    direction: (f32, f32),
    along: [f32; 2],
    across: [f32; 2],
}

/// Consecutive lines below each other, such as a paragraph or a column.
#[derive(Debug, Clone)]
struct Block {
    lines: Range<usize>,
    place: Place,
}

impl SelectableText {
    /// Prepares the text of a page.
    pub fn new(page: PageText) -> Self {
        let lines: Vec<Place> = (0..page.lines.len())
            .map(|line| Place::of_line(&page, line))
            .collect();
        Self {
            blocks: blocks(&lines),
            overlaps: overlaps(&page),
            lines,
            page,
        }
    }

    /// Returns the text this has been made from.
    pub fn page(&self) -> &PageText {
        &self.page
    }

    /// Returns the memory this takes, in bytes.
    pub fn size(&self) -> usize {
        size_of_val(self)
            + size_of_val(&*self.page.chars)
            + size_of_val(&*self.page.runs)
            + size_of_val(&*self.page.words)
            + size_of_val(&*self.page.lines)
            + size_of_val(&*self.lines)
            + size_of_val(&*self.blocks)
            + size_of_val(&*self.overlaps)
    }

    /// Returns whether there is text at `p`, rather than a gap or a margin.
    pub fn has_text_at(&self, p: Point) -> bool {
        self.find(p).is_some_and(|(line, char)| {
            let place = &self.lines[line];
            let [start, end] = place.extent(&self.page.chars[char]);
            // The blank between two words belongs to the text, that between two columns does not.
            let reach = (place.across[1] - place.across[0]) / 2.0;
            place.distance(p) == 0.0 && outside(place.along(p), [start, end]) <= reach
        })
    }

    /// Returns the end of a passage nearest to `p`: before or after the character there.
    ///
    /// Beside the text this is the start or end of a line, and between two lines
    /// it is in the nearer one. Returns `None` only if the page has no text.
    pub fn caret_at(&self, p: Point) -> Option<usize> {
        let (line, char) = self.find(p)?;
        let place = &self.lines[line];
        let [start, end] = place.extent(&self.page.chars[char]);
        Some(char + usize::from(place.along(p) > (start + end) / 2.0))
    }

    /// Returns the word nearest to `p`, without punctuation around it.
    pub fn word_at(&self, p: Point) -> Option<Range<usize>> {
        let (_, char) = self.find(p)?;
        let word = self.page.words.partition_point(|w| w.chars.end <= char);
        let word = self.page.words.get(word)?.chars.clone();
        let chars = &self.page.chars[word.clone()];
        let at = char.checked_sub(word.start)?;
        let start = (1..=at).rev().find(|&i| ends_word(chars, i)).unwrap_or(0);
        let end = (at + 1..chars.len())
            .find(|&i| ends_word(chars, i))
            .unwrap_or(chars.len());
        Some(word.start + start..word.start + end)
    }

    /// Returns the line nearest to `p`.
    pub fn line_at(&self, p: Point) -> Option<Range<usize>> {
        let (line, _) = self.find(p)?;
        Some(self.page.line_chars(&self.page.lines[line]))
    }

    /// Returns the areas covered by a passage, ready to draw.
    ///
    /// Usually that is one rectangle per line. None of them overlap, because
    /// translucent ones would be darker there.
    pub fn areas(&self, chars: Range<usize>) -> Vec<Rect> {
        let mut out: Vec<Rect> = Vec::new();
        let first = self.first_line(chars.start);
        // Where the areas of each line begin in `out`.
        let mut starts: Vec<usize> = Vec::new();
        let mut pieces = Vec::new();
        for line in first..self.page.lines.len() {
            let whole = self.page.line_chars(&self.page.lines[line]);
            if whole.start >= chars.end {
                break;
            }
            let part = whole.start.max(chars.start)..whole.end.min(chars.end);
            starts.push(out.len());
            pieces.clear();
            self.mark_line(line, part, &mut pieces);
            let key = |other: u32| [line as u32, other];
            let from = self.overlaps.partition_point(|&o| o < key(first as u32));
            let earlier = self.overlaps[from..].iter();
            for &[_, other] in earlier.take_while(|[later, _]| *later == line as u32) {
                let other = other as usize - first;
                let holes = starts[other]..starts[other + 1];
                pieces = cut_out(&pieces, &out[holes]);
            }
            out.extend(&pieces);
        }
        out
    }

    /// Returns the corners of the lines of a passage, which is what a marking in the file needs:
    /// top left, top right, bottom left and bottom right, as somebody sees them who reads the line.
    ///
    /// Unlike [`areas`](Self::areas), tilted lines are in one piece, and lines can overlap.
    pub fn quads(&self, chars: Range<usize>) -> Vec<[Point; 4]> {
        let mut out = Vec::new();
        for line in self.first_line(chars.start)..self.page.lines.len() {
            let whole = self.page.line_chars(&self.page.lines[line]);
            if whole.start >= chars.end {
                break;
            }
            let part = whole.start.max(chars.start)..whole.end.min(chars.end);
            let place = &self.lines[line];
            let words = self.page.words[self.page.lines[line].words.clone()].iter();
            let along = words
                .flat_map(|w| w.chars.start.max(part.start)..w.chars.end.min(part.end))
                .map(|char| place.extent(&self.page.chars[char]))
                .reduce(widen);
            out.extend(along.map(|along| place.corners(along)));
        }
        out
    }

    /// Returns the text of a passage for the clipboard.
    ///
    /// A soft hyphen at the end of a line joins the two parts of the word, and
    /// the line ends after it. A plain hyphen stays, together with the end of
    /// the line: nothing tells whether it belongs to the word, as in
    /// “well-known”, or to the line.
    pub fn excerpt(&self, chars: Range<usize>) -> Excerpt {
        let mut out = Excerpt::default();
        let mut previous = None;
        for line in &self.page.lines[self.first_line(chars.start)..] {
            if self.page.line_chars(line).start >= chars.end {
                break;
            }
            let mut joined = false;
            for (nth, word) in self.page.words[line.words.clone()].iter().enumerate() {
                let part = word.chars.start.max(chars.start)..word.chars.end.min(chars.end);
                let Some(part) = self.page.chars.get(part).filter(|part| !part.is_empty()) else {
                    continue;
                };
                if previous == Some(SOFT_HYPHEN) && nth == 0 && continues_word(&out, part) {
                    out.text.pop();
                    out.chars -= 1;
                    joined = true;
                } else if previous.is_some() {
                    let ends_line = nth == 0 || std::mem::take(&mut joined);
                    out.text.push(if ends_line { '\n' } else { ' ' });
                }
                part.iter().for_each(|c| out.push(c.c));
                previous = part.last().map(|c| c.c);
            }
        }
        out
    }

    /// Returns the first line that reaches past `char`.
    fn first_line(&self, char: usize) -> usize {
        let lines = &self.page.lines;
        lines.partition_point(|l| self.page.line_chars(l).end <= char)
    }

    /// Returns the line and the character nearest to `p`.
    fn find(&self, p: Point) -> Option<(usize, usize)> {
        // Blocks first: beside the short last line of a paragraph, that line counts and not
        // the next column, however near it is.
        let mut best: Option<([f32; 2], usize)> = None;
        for block in &self.blocks {
            let distance = block.place.distance(p);
            if best.is_some_and(|([least, _], _)| distance > least) {
                continue;
            }
            let Some(line) = self.nearest_line(block, p) else {
                continue;
            };
            let distance = [distance, self.lines[line].distance(p)];
            if best.is_none_or(|(least, _)| distance < least) {
                best = Some((distance, line));
            }
        }
        let (_, line) = best?;
        let place = &self.lines[line];
        let along = place.along(p);
        let words = &self.page.words[self.page.lines[line].words.clone()];
        let chars = words.iter().flat_map(|w| w.chars.clone());
        let distance = |&char: &usize| outside(along, place.extent(&self.page.chars[char]));
        let char = chars.min_by(|a, b| distance(a).total_cmp(&distance(b)))?;
        Some((line, char))
    }

    /// Returns the line of `block` that is at the height of `p`, or closest to it.
    fn nearest_line(&self, block: &Block, p: Point) -> Option<usize> {
        let distance = |&line: &usize| {
            let place = &self.lines[line];
            let across = place.across(p);
            let middle = (place.across[0] + place.across[1]) / 2.0;
            (outside(across, place.across), (across - middle).abs())
        };
        block.lines.clone().min_by(|a, b| {
            let (a, b) = (distance(a), distance(b));
            a.0.total_cmp(&b.0).then(a.1.total_cmp(&b.1))
        })
    }

    /// Adds the areas of the characters `part` of a line to `out`.
    fn mark_line(&self, line: usize, part: Range<usize>, out: &mut Vec<Rect>) {
        let line = &self.page.lines[line];
        let whole = self.page.line_chars(line);
        let direction = self.page.direction(whole.start);
        if part == whole && is_parallel(direction) {
            out.push(line.bbox);
            return;
        }
        let words = self.page.words[line.words.clone()].iter();
        let chars = words
            .flat_map(|w| w.chars.start.max(part.start)..w.chars.end.min(part.end))
            .map(|i| self.page.chars[i].bbox);
        let level = direction.0.abs() >= direction.1.abs();
        if is_parallel(direction) {
            // As tall as the whole line, so that the height stays the same while dragging.
            out.extend(chars.reduce(Rect::union).map(|r| {
                let (x, y) = if level {
                    (r, line.bbox)
                } else {
                    (line.bbox, r)
                };
                Rect {
                    x0: x.x0,
                    x1: x.x1,
                    y0: y.y0,
                    y1: y.y1,
                }
            }));
            return;
        }
        // One rectangle around tilted text would cover half of the page.
        let height = |r: Rect| if level { r.height() } else { r.width() };
        let mut piece: Option<(Rect, f32)> = None;
        for char in chars {
            piece = match piece {
                Some((r, limit)) if height(r.union(char)) <= limit => Some((r.union(char), limit)),
                finished => {
                    add_beside(finished.map(|(r, _)| r), out);
                    Some((char, height(char) * PIECE_HEIGHT))
                }
            };
        }
        add_beside(piece.map(|(r, _)| r), out);
    }
}

impl Excerpt {
    /// Returns whether most of the characters are unreadable, though they are there to see.
    pub fn is_mostly_unknown(&self) -> bool {
        self.unknown * 2 > self.chars
    }

    fn push(&mut self, c: char) {
        self.chars += 1;
        // Broken fonts name control characters, and a zero ends the text in the clipboard.
        if c == char::REPLACEMENT_CHARACTER || c.is_control() {
            self.unknown += 1;
            self.text.push(char::REPLACEMENT_CHARACTER);
        } else {
            // Within a line it is there to see. Many fonts pass off plain hyphens as soft ones.
            self.text.push(if c == SOFT_HYPHEN { '-' } else { c });
        }
    }
}

impl Place {
    fn of_line(page: &PageText, line: usize) -> Self {
        let line = &page.lines[line];
        let chars = page.line_chars(line);
        let mut out = Self {
            direction: page.direction(chars.start),
            along: [f32::INFINITY, f32::NEG_INFINITY],
            across: [f32::INFINITY, f32::NEG_INFINITY],
        };
        if is_parallel(out.direction) {
            let b = line.bbox;
            for p in [Point { x: b.x0, y: b.y0 }, Point { x: b.x1, y: b.y1 }] {
                out.along = widen(out.along, [out.along(p); 2]);
                out.across = widen(out.across, [out.across(p); 2]);
            }
            return out;
        }
        // The box of tilted text says little about its place, unlike origin and font size.
        for word in &page.words[line.words.clone()] {
            for c in &page.chars[word.chars.clone()] {
                let run = &page.runs[c.run as usize];
                let [above, below] = if run.vertical { [0.5, 0.5] } else { [0.8, 0.2] };
                let base = out.across(c.origin);
                let [above, below] = [above, below].map(|share: f32| share * run.font_size);
                out.along = widen(out.along, out.extent(c));
                out.across = widen(out.across, [base - above, base + below]);
            }
        }
        out
    }

    fn along(&self, p: Point) -> f32 {
        p.x * self.direction.0 + p.y * self.direction.1
    }

    /// Grows from one line to the next.
    fn across(&self, p: Point) -> f32 {
        p.y * self.direction.0 - p.x * self.direction.1
    }

    /// Returns where a character starts and ends along the line.
    fn extent(&self, c: &TextChar) -> [f32; 2] {
        if !is_parallel(self.direction) {
            let start = self.along(c.origin);
            return [start, start + c.advance];
        }
        let (a, b) = (
            self.along(Point {
                x: c.bbox.x0,
                y: c.bbox.y0,
            }),
            self.along(Point {
                x: c.bbox.x1,
                y: c.bbox.y1,
            }),
        );
        [a.min(b), a.max(b)]
    }

    /// Returns the corners of a part of the line, as high as all of it.
    fn corners(&self, along: [f32; 2]) -> [Point; 4] {
        let (dx, dy) = self.direction;
        // The way back from `along` and `across`.
        let at = |along: f32, across: f32| Point {
            x: along * dx - across * dy,
            y: along * dy + across * dx,
        };
        let ([start, end], [top, bottom]) = (along, self.across);
        [
            at(start, top),
            at(end, top),
            at(start, bottom),
            at(end, bottom),
        ]
    }

    /// Returns how far `p` is outside, 0 inside.
    fn distance(&self, p: Point) -> f32 {
        outside(self.along(p), self.along).hypot(outside(self.across(p), self.across))
    }

    fn height(&self) -> f32 {
        self.across[1] - self.across[0]
    }

    /// Returns whether `next` is the line below this one in the same block.
    fn goes_on_with(&self, next: &Self) -> bool {
        let (a, b) = (self.direction, next.direction);
        let same_direction = a.0 * b.0 + a.1 * b.1 > SAME_DIRECTION;
        let (lower, higher) = (
            self.height().min(next.height()),
            self.height().max(next.height()),
        );
        let gap = next.across[0] - self.across[1];
        same_direction
            && higher <= lower * BLOCK_HEIGHT
            && next.across[0] > self.across[0]
            && gap <= lower * BLOCK_GAP
            && next.along[0] < self.along[1]
            && next.along[1] > self.along[0]
    }
}

impl PageText {
    fn direction(&self, char: usize) -> (f32, f32) {
        self.runs[self.chars[char].run as usize].direction
    }
}

fn is_parallel(direction: (f32, f32)) -> bool {
    direction.0.abs() > PARALLEL || direction.1.abs() > PARALLEL
}

fn outside(v: f32, [start, end]: [f32; 2]) -> f32 {
    (start - v).max(v - end).max(0.0)
}

fn widen(a: [f32; 2], b: [f32; 2]) -> [f32; 2] {
    [a[0].min(b[0]), a[1].max(b[1])]
}

fn blocks(lines: &[Place]) -> Vec<Block> {
    let mut out: Vec<Block> = Vec::new();
    for (i, line) in lines.iter().enumerate() {
        match out.last_mut() {
            Some(block) if lines[i - 1].goes_on_with(line) => {
                block.lines.end = i + 1;
                block.place.along = widen(block.place.along, line.along);
                block.place.across = widen(block.place.across, line.across);
            }
            _ => out.push(Block {
                lines: i..i + 1,
                place: *line,
            }),
        }
    }
    out
}

/// Finds the lines whose boxes overlap, as superscripts and tight spacing make them.
fn overlaps(page: &PageText) -> Vec<[u32; 2]> {
    let bbox = |line: u32| page.lines[line as usize].bbox;
    let mut by_top: Vec<u32> = (0..page.lines.len() as u32).collect();
    by_top.sort_by(|&a, &b| bbox(a).y0.total_cmp(&bbox(b).y0));
    let mut out = Vec::new();
    for (i, &a) in by_top.iter().enumerate() {
        let below = by_top[i + 1..].iter();
        for &b in below.take_while(|&&b| bbox(b).y0 < bbox(a).y1) {
            if overlap(bbox(a), bbox(b)).is_some() {
                if out.len() >= page.lines.len() * OVERLAPS_PER_LINE {
                    out.sort_unstable();
                    return out;
                }
                out.push([a.max(b), a.min(b)]);
            }
        }
    }
    out.sort_unstable();
    out
}

fn overlap(a: Rect, b: Rect) -> Option<Rect> {
    let r = Rect {
        x0: a.x0.max(b.x0),
        y0: a.y0.max(b.y0),
        x1: a.x1.min(b.x1),
        y1: a.y1.min(b.y1),
    };
    (r.x0 < r.x1 && r.y0 < r.y1).then_some(r)
}

/// Returns what is left of `areas` without `holes`.
fn cut_out(areas: &[Rect], holes: &[Rect]) -> Vec<Rect> {
    let mut areas = areas.to_vec();
    for &hole in holes {
        areas = areas.iter().flat_map(|&r| around(r, hole)).collect();
    }
    areas
}

/// Returns the parts of `r` outside of `hole`: above, below, left and right of it.
fn around(r: Rect, hole: Rect) -> impl Iterator<Item = Rect> {
    let hole = overlap(r, hole);
    let parts = hole.map_or([Some(r), None, None, None], |h| {
        let beside = Rect {
            y0: h.y0,
            y1: h.y1,
            ..r
        };
        [
            Some(Rect { y1: h.y0, ..r }),
            Some(Rect { y0: h.y1, ..r }),
            Some(Rect { x1: h.x0, ..beside }),
            Some(Rect { x0: h.x1, ..beside }),
        ]
    });
    parts
        .into_iter()
        .flatten()
        .filter(|r| r.x0 < r.x1 && r.y0 < r.y1)
}

/// Adds a piece of tilted text without what the pieces before it cover.
fn add_beside(piece: Option<Rect>, out: &mut Vec<Rect>) {
    /// Areas that can still touch the next piece; those before are further up the line.
    const NEARBY: usize = 8;
    if let Some(piece) = piece {
        let nearby = &out[out.len().saturating_sub(NEARBY)..];
        let rest = cut_out(&[piece], nearby);
        out.extend(rest);
    }
}

/// Returns whether `next` goes on with the word that a soft hyphen at the end of `before` divides.
fn continues_word(before: &Excerpt, next: &[TextChar]) -> bool {
    let divided = before.text.chars().rev().nth(1);
    divided.is_some_and(char::is_alphanumeric) && next[0].c.is_alphanumeric()
}

/// Returns whether a double click tells `chars[i - 1]` and `chars[i]` apart.
fn ends_word(chars: &[TextChar], i: usize) -> bool {
    let at = |i: usize| chars.get(i).map(|c| c.c);
    let (Some(a), Some(b)) = (at(i - 1), at(i)) else {
        return true;
    };
    let is_digit = |c: Option<char>| c.is_some_and(char::is_numeric);
    let is_letter = |c: Option<char>| c.is_some_and(is_in_word);
    // “don’t”, “irs.gov” and “1,234.56” are one word, a full stop at the end is not part of it.
    let joins = |mark: char, before: Option<char>, after: Option<char>| match mark {
        '\'' | '\u{2019}' | '.' => is_letter(before) && is_letter(after),
        ',' => is_digit(before) && is_digit(after),
        _ => false,
    };
    if joins(b, Some(a), at(i + 1)) || i >= 2 && joins(a, at(i - 2), Some(b)) {
        return false;
    }
    match (is_in_word(a), is_in_word(b)) {
        // Chinese and Japanese have no blanks; a change of script is the best hint there is.
        (true, true) => script(a) != script(b),
        // Repeated signs such as the dots of a table of contents belong together.
        (false, false) => a != b,
        _ => true,
    }
}

fn is_in_word(c: char) -> bool {
    // Combining accents of Latin, Greek and Cyrillic are letters to a reader.
    c.is_alphanumeric() || c == '_' || c == SOFT_HYPHEN || ('\u{300}'..='\u{36F}').contains(&c)
}

fn script(c: char) -> u8 {
    match c {
        '\u{3040}'..='\u{309F}' => 1,
        '\u{30A0}'..='\u{30FF}' | '\u{31F0}'..='\u{31FF}' => 2,
        c if is_cjk(c) => 3,
        _ => 0,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::TextRun;
    use crate::layout::tests::page;

    fn at(x: f32, y: f32) -> Point {
        Point { x, y }
    }

    fn text(lines: &[&str]) -> SelectableText {
        SelectableText::new(page(lines))
    }

    /// Moves characters by a distance of their own and groups the page anew.
    fn moved(lines: &[&str], by: impl Fn(usize) -> (f32, f32)) -> SelectableText {
        let mut p = page(lines);
        for (i, c) in p.chars.iter_mut().enumerate() {
            let (dx, dy) = by(i);
            c.origin = at(c.origin.x + dx, c.origin.y + dy);
            c.bbox = Rect {
                x0: c.bbox.x0 + dx,
                y0: c.bbox.y0 + dy,
                x1: c.bbox.x1 + dx,
                y1: c.bbox.y1 + dy,
            };
        }
        SelectableText::new(PageText::new(p.width, p.height, p.chars, p.runs))
    }

    /// Turns a page around its origin, `turn` being the new direction of its text.
    fn turned(lines: &[&str], turn: (f32, f32)) -> SelectableText {
        let p = page(lines);
        let rotate = |p: Point| at(p.x * turn.0 - p.y * turn.1, p.x * turn.1 + p.y * turn.0);
        let chars = p.chars.iter().map(|c| {
            let b = c.bbox;
            let corners = [(b.x0, b.y0), (b.x1, b.y0), (b.x0, b.y1), (b.x1, b.y1)];
            TextChar {
                origin: rotate(c.origin),
                bbox: Rect::from_points(corners.map(|(x, y)| rotate(at(x, y)))).unwrap(),
                ..*c
            }
        });
        let runs = p.runs.iter().map(|r| TextRun {
            direction: turn,
            ..r.clone()
        });
        SelectableText::new(PageText::new(200.0, 200.0, chars.collect(), runs.collect()))
    }

    fn read(text: &SelectableText, chars: Option<Range<usize>>) -> String {
        text.excerpt(chars.unwrap()).text
    }

    #[test]
    fn an_end_is_on_the_nearer_side_of_the_character() {
        let t = text(&["Hello world"]);
        // The first character reaches from 10 to 15.
        assert_eq!(t.caret_at(at(12.0, 18.0)), Some(0));
        assert_eq!(t.caret_at(at(13.0, 18.0)), Some(1));
        assert_eq!(t.caret_at(at(17.4, 18.0)), Some(1));
    }

    #[test]
    fn beside_a_line_is_its_start_or_end() {
        let t = text(&["first", "second line"]);
        assert_eq!(t.caret_at(at(-50.0, 18.0)), Some(0));
        assert_eq!(t.caret_at(at(190.0, 18.0)), Some(5));
        assert_eq!(t.caret_at(at(190.0, 32.0)), Some(16));
        assert_eq!(
            t.caret_at(at(17.4, -40.0)),
            Some(1),
            "above, in the first line"
        );
        assert_eq!(t.caret_at(at(17.4, 180.0)), Some(6), "below, in the last");
        assert_eq!(text(&[]).caret_at(at(0.0, 0.0)), None);
    }

    #[test]
    fn between_two_lines_the_nearer_one_counts() {
        // The boxes end at 22 and begin at 26.
        let t = text(&["above", "below"]);
        assert_eq!(t.caret_at(at(10.0, 23.5)), Some(0));
        assert_eq!(t.caret_at(at(10.0, 24.5)), Some(5));
        assert!(!t.has_text_at(at(12.0, 24.0)));
    }

    #[test]
    fn a_short_line_wins_over_the_next_column() {
        // The second column starts at 100, 75 points right of the end of “end”.
        let lines = ["a line of text", "end", "column", "two"];
        let t = moved(&lines, |i| if i < 17 { (0.0, 0.0) } else { (90.0, -28.0) });
        assert_eq!(t.caret_at(at(70.0, 32.0)), Some(17));
        assert_eq!(t.caret_at(at(98.0, 18.0)), Some(17), "start of “column”");
        assert_eq!(read(&t, t.line_at(at(98.0, 18.0))), "column");
    }

    #[test]
    fn below_a_short_column_beside_a_long_one_stays_in_the_short_one() {
        let lines = ["left 1", "left 2", "left 3", "left 4", "right"];
        let t = moved(&lines, |i| if i < 24 { (0.0, 0.0) } else { (50.0, -56.0) });
        assert_eq!(read(&t, t.line_at(at(70.0, 32.0))), "right");
        assert_eq!(read(&t, t.line_at(at(38.0, 46.0))), "left 3");
    }

    #[test]
    fn a_heading_does_not_reach_into_the_columns_below() {
        let lines = [
            "A heading over both",
            "left 1",
            "left 2",
            "left 3",
            "right 1",
        ];
        let mut p = page(&lines);
        for (i, c) in p.chars.iter_mut().enumerate() {
            if i < 19 {
                c.bbox.y0 -= 6.0;
            } else if i >= 37 {
                c.origin = at(c.origin.x + 60.0, c.origin.y - 42.0);
                c.bbox.x0 += 60.0;
                c.bbox.x1 += 60.0;
                c.bbox.y0 -= 42.0;
                c.bbox.y1 -= 42.0;
            }
        }
        let t = SelectableText::new(PageText::new(200.0, 200.0, p.chars, p.runs));
        // Below the only line of the right column, next to the third of the left one.
        assert_eq!(read(&t, t.line_at(at(90.0, 58.0))), "right 1");
    }

    #[test]
    fn only_text_counts_as_text() {
        let t = moved(&["one two  far"], |i| {
            if i < 9 { (0.0, 0.0) } else { (60.0, 0.0) }
        });
        assert!(t.has_text_at(at(12.0, 18.0)));
        assert!(t.has_text_at(at(27.0, 18.0)), "the blank between two words");
        assert!(
            !t.has_text_at(at(80.0, 18.0)),
            "the gap between two columns"
        );
        assert!(!t.has_text_at(at(5.0, 18.0)) && !t.has_text_at(at(12.0, 30.0)));
    }

    #[test]
    fn turned_text_is_found_like_level_text() {
        let lines = ["first line", "second", "third one"];
        let level = text(&lines);
        let tilt = (0.8, 0.6);
        for turn in [(0.0, 1.0), (0.0, -1.0), (-1.0, 0.0), tilt] {
            let t = turned(&lines, turn);
            for x in (0..40).map(|x| x as f32 * 3.1) {
                for y in (0..20).map(|y| y as f32 * 3.7) {
                    let p = at(x * turn.0 - y * turn.1, x * turn.1 + y * turn.0);
                    let expected = level.caret_at(at(x, y));
                    assert_eq!(t.caret_at(p), expected, "{turn:?} at {x}, {y}");
                }
            }
        }
    }

    #[test]
    fn vertical_text_runs_down_and_its_lines_to_the_left() {
        // Two columns of characters 10 points high, at x = 100 and, after it, x = 80.
        let mut chars = Vec::new();
        for (run, column) in ["縦書き", "テスト"].iter().enumerate() {
            for (row, c) in column.chars().enumerate() {
                let (x, y) = (100.0 - 20.0 * run as f32, 10.0 + 10.0 * row as f32);
                chars.push(TextChar {
                    c,
                    run: run as u32,
                    bbox: Rect {
                        x0: x - 5.0,
                        y0: y,
                        x1: x + 5.0,
                        y1: y + 10.0,
                    },
                    origin: at(x, y),
                    advance: 10.0,
                });
            }
        }
        let run = |chars| TextRun {
            chars,
            bbox: Rect::default(),
            font_size: 10.0,
            direction: (0.0, 1.0),
            vertical: true,
            visible: true,
        };
        let runs = vec![run(0..3), run(3..6)];
        let t = SelectableText::new(PageText::new(200.0, 200.0, chars, runs));
        assert_eq!(t.caret_at(at(101.0, 13.0)), Some(0));
        assert_eq!(t.caret_at(at(101.0, 27.0)), Some(2));
        assert_eq!(
            t.caret_at(at(83.0, 90.0)),
            Some(6),
            "below the second column"
        );
        assert_eq!(t.caret_at(at(94.0, 2.0)), Some(0), "between the columns");
        assert_eq!(read(&t, t.line_at(at(20.0, 20.0))), "テスト");
        assert_eq!(t.excerpt(1..5).text, "書き\nテス");
        let areas = t.areas(1..5);
        assert_eq!((areas[0].y0, areas[0].y1), (20.0, 40.0));
        assert_eq!((areas[1].x0, areas[1].y1), (75.0, 30.0));
    }

    #[test]
    fn a_word_ends_at_punctuation() {
        let t = text(&["(See irs.gov, don\u{2019}t pay $1,234.56 to_day...)"]);
        let word = |x: usize| read(&t, t.word_at(at(12.0 + 5.0 * x as f32, 18.0)));
        assert_eq!(word(0), "(");
        assert_eq!(word(2), "See");
        assert_eq!(word(6), "irs.gov");
        assert_eq!(word(12), ",");
        assert_eq!(word(17), "don\u{2019}t");
        assert_eq!(word(24), "$");
        assert_eq!(word(27), "1,234.56");
        assert_eq!(word(36), "to_day");
        assert_eq!(word(41), "...");
        let t = text(&["縦書きのテスト", "e\u{301}t\u{e9}"]);
        assert_eq!(read(&t, t.word_at(at(12.0, 18.0))), "縦書");
        assert_eq!(read(&t, t.word_at(at(32.0, 18.0))), "テスト");
        assert_eq!(read(&t, t.word_at(at(12.0, 32.0))), "e\u{301}t\u{e9}");
    }

    #[test]
    fn beside_a_line_the_nearest_word_and_the_whole_line_are_selected() {
        let t = text(&["one two", "three four"]);
        assert_eq!(read(&t, t.word_at(at(150.0, 18.0))), "two");
        assert_eq!(read(&t, t.line_at(at(150.0, 32.0))), "three four");
        assert_eq!(t.line_at(at(150.0, 32.0)), Some(7..17));
    }

    #[test]
    fn a_part_of_a_line_is_as_tall_as_the_line() {
        let mut p = page(&["mc2 is", "energy"]);
        p.chars[2].origin.y -= 3.5;
        p.chars[2].bbox.y0 -= 3.5;
        let t = SelectableText::new(PageText::new(200.0, 200.0, p.chars, p.runs));
        let areas = t.areas(4..9);
        assert_eq!(areas.len(), 2);
        let part = areas[0];
        assert_eq!(
            (part.x0, part.y0, part.x1, part.y1),
            (30.0, 8.5, 40.0, 22.0)
        );
        assert_eq!((areas[1].x0, areas[1].x1), (10.0, 25.0));
        assert_eq!(t.areas(0..12)[0], t.page().lines[0].bbox);
        assert!(t.areas(3..3).is_empty() && t.areas(3..4).is_empty());
    }

    #[test]
    fn areas_never_overlap_and_cover_all_of_the_text() {
        // Lines closer than their height, one right on top of another and one across them all.
        let lines = [
            "tight lines",
            "tight lines",
            "tight lines",
            "over it",
            "tilted text",
        ];
        let t = moved(&lines, |i| match i {
            0..33 => (0.0, -7.0 * (i / 11) as f32),
            33..40 => (3.0, -56.0 + 14.0),
            _ => (0.0, -40.0),
        });
        let tilted = turned(&["tilted text", "and more"], (0.8, 0.6));
        for t in [t, tilted] {
            let all = t.page().chars.len();
            for part in [0..all, 5..all - 3, 12..30, 35..36, 0..1] {
                let areas = t.areas(part.clone());
                for (i, &a) in areas.iter().enumerate() {
                    let later = &areas[i + 1..];
                    assert!(later.iter().all(|&b| overlap(a, b).is_none()), "{part:?}");
                }
                for c in &t.page().chars[part.start.min(all)..part.end.min(all)] {
                    let b = c.bbox;
                    let middle = at((b.x0 + b.x1) / 2.0, (b.y0 + b.y1) / 2.0);
                    let covered = areas.iter().any(|r| r.contains(middle));
                    assert!(covered || c.c == ' ', "{part:?} misses {c:?}");
                }
            }
        }
    }

    #[test]
    fn a_line_on_top_of_another_can_be_selected_alone() {
        let t = moved(&["twice", "twice"], |i| {
            (0.0, if i < 5 { 0.0 } else { -14.0 })
        });
        assert_eq!(t.areas(5..10), [t.page().lines[1].bbox]);
        assert_eq!(t.areas(0..10), [t.page().lines[0].bbox]);
    }

    #[test]
    fn tilted_text_is_marked_closely() {
        let t = turned(&["a watermark across the page"], (0.8, 0.6));
        let area = |rects: &[Rect]| rects.iter().map(|r| r.width() * r.height()).sum::<f32>();
        let all = t.areas(0..27);
        assert!(all.len() > 5);
        assert!(area(&all) < area(&[t.page().lines[0].bbox]) / 3.0);
    }

    #[test]
    fn copied_text_has_the_lines_of_the_page() {
        let t = text(&["Hello  world,", "second line"]);
        assert_eq!(t.excerpt(0..24).text, "Hello world,\nsecond line");
        assert_eq!(t.excerpt(3..17).text, "lo world,\nseco");
        assert_eq!(t.excerpt(5..7).text, "", "only blanks");
        assert_eq!(t.excerpt(0..999).text, t.excerpt(0..24).text);
        assert_eq!(t.excerpt(500..999), Excerpt::default());
        assert_eq!(t.excerpt(0..24).chars, 21);
    }

    #[test]
    fn a_soft_hyphen_joins_the_word_and_a_plain_one_stays() {
        let t = text(&["die Silben\u{AD}", "trennung ist", "well-", "known"]);
        let all = t.excerpt(0..99);
        assert_eq!(all.text, "die Silbentrennung\nist\nwell-\nknown");
        assert_eq!(all.chars, 30);
        // Selected up to the hyphen, it is there to see and there to copy.
        assert_eq!(t.excerpt(4..11).text, "Silben-");
        let t = text(&["co\u{AD}operate a\u{AD}", "b\u{AD}", "c \u{AD}", "d"]);
        assert_eq!(t.excerpt(0..99).text, "co-operate abc\n-\nd");
    }

    #[test]
    fn unknown_characters_are_counted_and_none_ends_the_text() {
        let t = text(&["a\u{FFFD}\u{0}\u{7}b"]);
        let e = t.excerpt(0..5);
        assert_eq!(e.text, "a\u{FFFD}\u{FFFD}\u{FFFD}b");
        assert!((e.chars, e.unknown) == (5, 3) && e.is_mostly_unknown());
        assert!(!Excerpt::default().is_mostly_unknown());
    }

    #[test]
    fn corners_are_those_that_a_reader_of_the_line_sees() {
        let lines = ["first line", "second"];
        // “line” and “sec”.
        let chars = 5..12;
        let upright = text(&lines).quads(chars.clone());
        let areas = text(&lines).areas(chars.clone());
        let corners = |r: &Rect| [(r.x0, r.y0), (r.x1, r.y0), (r.x0, r.y1), (r.x1, r.y1)];
        let expected = areas.iter().map(|r| corners(r).map(|(x, y)| at(x, y)));
        assert_eq!(upright, expected.collect::<Vec<_>>());
        assert_eq!(upright.len(), 2);

        // A line that runs down has its top on the right side, and so on.
        for turn in [(0.0, 1.0), (-1.0, 0.0), (0.0, -1.0), (0.8, 0.6)] {
            let rotate = |p: Point| at(p.x * turn.0 - p.y * turn.1, p.x * turn.1 + p.y * turn.0);
            let found = turned(&lines, turn).quads(chars.clone());
            assert_eq!(found.len(), 2);
            for (found, upright) in found.iter().zip(&upright) {
                for (found, upright) in found.iter().zip(upright) {
                    let expected = rotate(*upright);
                    let distance = (found.x - expected.x).hypot(found.y - expected.y);
                    assert!(
                        distance < 0.01,
                        "{turn:?}: {found:?} instead of {expected:?}"
                    );
                }
            }
        }
        assert!(text(&lines).quads(3..3).is_empty());
        assert!(text(&[]).quads(0..usize::MAX).is_empty());
    }
}
