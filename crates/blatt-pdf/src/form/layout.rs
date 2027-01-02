//! Where the letters of a text are in a field. The window shows a caret there while somebody writes,
//! and the picture in the file has the letters in the same places.

use super::face::Face;
use super::style::{Align, Style};
use super::{Field, FieldKind};

/// Largest size that is chosen for a text of several lines, and the smallest one of all.
const USUAL: f32 = 12.0;
const LEAST: f32 = 4.0;
/// How much higher than its text a field of one line is, if the size depends on the room.
const AIR: f32 = 1.35;
/// How wide the box is that takes the place of a character that no font has, in shares of the size.
pub const BOX: f32 = 0.6;

/// A text in the box of a widget. All places are in the coordinates of [`Style`].
#[derive(Debug, Clone, PartialEq)]
pub struct Layout {
    /// The size of the letters in points.
    pub size: f32,
    /// At least one, also if there is no text.
    pub lines: Vec<Line>,
    /// How far lines reach above and below where their letters stand.
    ascent: f32,
    descent: f32,
    /// Left, bottom, right and top side of what the text can fill.
    pub room: [f32; 4],
    /// Whether there is more text than room.
    pub is_overfull: bool,
    is_multiline: bool,
}

/// A line of text.
#[derive(Debug, Clone, PartialEq)]
pub struct Line {
    /// Where the letters stand.
    pub baseline: f32,
    /// Where each of the letters is.
    pub(super) letters: Vec<Letter>,
    /// Where the line ends in the text, and on the page.
    end: usize,
    right: f32,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Letter {
    /// Its first byte in the text.
    at: usize,
    /// What is shown, which is something else in a field for passwords.
    pub c: char,
    /// Which one of the fonts has it, if any does.
    pub face: Option<usize>,
    pub x: f32,
}

impl Line {
    fn start(&self) -> usize {
        self.letters.first().map_or(self.end, |letter| letter.at)
    }

    /// Returns all places for the caret in this line, each with its distance from the left.
    fn stops(&self) -> impl DoubleEndedIterator<Item = (usize, f32)> {
        let letters = self.letters.iter().map(|letter| (letter.at, letter.x));
        letters.chain([(self.end, self.right)])
    }
}

/// A letter that has no place yet.
#[derive(Clone, Copy)]
struct Loose {
    at: usize,
    c: char,
    face: Option<usize>,
    /// In shares of the size.
    width: f32,
}

impl Layout {
    /// Arranges `text` in a field that looks like `style`.
    pub(super) fn new(field: &Field, style: &Style, faces: &[&Face], text: &str) -> Self {
        let (is_multiline, is_password, cells) = match field.kind {
            FieldKind::Text {
                is_multiline,
                is_password,
                max_len,
                is_comb,
                ..
            } => (is_multiline, is_password, max_len.filter(|_| is_comb)),
            _ => (false, false, None),
        };
        let letters = loose(text, faces, is_password);
        let used = |nth: usize| nth == 0 || letters.iter().any(|letter| letter.face == Some(nth));
        let height = |of: fn(&Face) -> f32| -> f32 {
            let used = faces.iter().enumerate().filter(|(nth, _)| used(*nth));
            used.map(|(_, face)| of(face).abs()).fold(0.0, f32::max)
        };
        let (ascent, descent) = (height(|face| face.ascent), height(|face| face.descent));
        let line = ascent + descent;
        let padding = style.padding();
        let side = padding.min(style.width / 2.0);
        let room = [side, padding, style.width - side, style.height - padding];
        let (width, height) = (room[2] - room[0], style.height - padding);

        let mut layout = Self {
            size: style.size,
            lines: Vec::new(),
            ascent,
            descent,
            room,
            is_overfull: false,
            is_multiline,
        };
        if let Some(cells) = cells {
            layout.size = Self::usual_size(style, line, None);
            layout.fill_cells(style, &letters, text.len(), cells.max(1));
        } else if is_multiline {
            let mut size = if style.size > 0.0 { style.size } else { USUAL };
            let mut lines = wrapped(&letters, text, width / size);
            // Without a size of its own, the text gets smaller until it fits.
            while style.size == 0.0 && size > LEAST && lines.len() as f32 * line * size > height {
                size = (size - 0.5).max(LEAST);
                lines = wrapped(&letters, text, width / size);
            }
            layout.size = size;
            layout.is_overfull = lines.len() as f32 * line * size > height + 0.01;
            let top = room[3] - ascent * size;
            for (nth, (letters, end)) in lines.into_iter().enumerate() {
                let baseline = top - nth as f32 * line * size;
                layout.add_line(&letters, end, baseline, style.align);
            }
        } else {
            let wide: f32 = letters.iter().map(|letter| letter.width).sum();
            layout.size = Self::usual_size(style, line, Some(width / wide));
            layout.is_overfull = wide * layout.size > width + 0.01;
            let baseline = layout.middle(style);
            layout.add_line(&letters, text.len(), baseline, style.align);
        }
        for letter in layout.lines.iter_mut().flat_map(|line| &mut line.letters) {
            letter.at = letter.at.min(text.len());
        }
        layout
    }

    /// Returns the size of text in a field of one line, which is not larger than `most` if it depends
    /// on the room.
    fn usual_size(style: &Style, line: f32, most: Option<f32>) -> f32 {
        if style.size > 0.0 {
            return style.size;
        }
        let high = (style.height - 2.0 * style.frame()) / line.max(1.0) / (AIR / 1.156);
        let size = high.min(most.unwrap_or(f32::MAX)).max(LEAST);
        // A size that needs few digits, and never one that is too large.
        (size * 100.0).floor() / 100.0
    }

    /// Returns where letters stand that are in the middle between top and bottom.
    fn middle(&self, style: &Style) -> f32 {
        (style.height - (self.ascent + self.descent) * self.size) / 2.0 + self.descent * self.size
    }

    /// Adds a line that is `align`ed in the room. One that is too wide begins at the left.
    fn add_line(&mut self, letters: &[Loose], end: usize, baseline: f32, align: Align) {
        // Spaces at the end of a line can hang over, but the caret has to go there.
        let wide: f32 = letters.iter().map(|letter| letter.width * self.size).sum();
        let free = (self.room[2] - self.room[0] - wide).max(0.0);
        let mut x = self.room[0]
            + match align {
                Align::Left => 0.0,
                Align::Center => free / 2.0,
                Align::Right => free,
            };
        let letters = letters.iter().map(|letter| {
            let Loose { at, c, face, width } = *letter;
            let placed = Letter { at, c, face, x };
            x += width * self.size;
            placed
        });
        let letters = letters.collect();
        self.lines.push(Line {
            baseline,
            letters,
            end,
            right: x,
        });
    }

    /// Puts each letter in the middle of a cell of its own. If there are more letters than cells, which
    /// some files have from the beginning, they move together so that all of them can be seen.
    fn fill_cells(&mut self, style: &Style, letters: &[Loose], end: usize, cells: u32) {
        self.is_overfull = letters.len() > cells as usize;
        let cell = style.width / cells.max(letters.len() as u32) as f32;
        if self.is_overfull {
            let widest = letters.iter().map(|letter| letter.width);
            let widest = widest.fold(0.1, f32::max);
            self.size = self.size.min(cell / widest);
        }
        let free = (cells as usize).saturating_sub(letters.len()) as f32;
        let first = match style.align {
            Align::Left => 0.0,
            Align::Center => (free / 2.0).floor(),
            Align::Right => free,
        };
        let baseline = self.middle(style);
        let placed = letters.iter().zip(0..).map(|(letter, nth)| Letter {
            at: letter.at,
            c: letter.c,
            face: letter.face,
            x: (first + nth as f32 + 0.5) * cell - letter.width * self.size / 2.0,
        });
        let letters: Vec<Letter> = placed.collect();
        self.lines.push(Line {
            baseline,
            right: (first + letters.len() as f32) * cell,
            letters,
            end,
        });
    }

    /// Returns the nearest place for the caret in the line that is there.
    pub fn offset_at(&self, x: f32, y: f32) -> usize {
        let high = (self.ascent + self.descent) * self.size;
        let below = |line: &Line| line.baseline - self.descent * self.size;
        let line = self.lines.iter().find(|line| y > below(line));
        let line = line.or(self.lines.last()).filter(|_| high > 0.0);
        line.map_or(0, |line| self.nearest(line, x))
    }

    fn nearest(&self, line: &Line, x: f32) -> usize {
        let distance = |stop: &(usize, f32)| (stop.1 - x).abs();
        let stops = self.stops(line);
        let nearest = stops.min_by(|a, b| distance(a).total_cmp(&distance(b)));
        nearest.map_or(0, |(at, _)| at)
    }

    /// Returns the places for the caret that belong to a line. The end of one that goes on below
    /// belongs to the next one.
    fn stops<'l>(&self, line: &'l Line) -> impl Iterator<Item = (usize, f32)> + use<'l> {
        let next = self.lines.iter().map(Line::start);
        let goes_on = next.skip(1).any(|start| start == line.end);
        let last = line.end;
        let only = line.letters.is_empty();
        line.stops()
            .filter(move |(at, _)| only || !goes_on || *at != last)
    }

    /// Returns which line has this place of the text.
    fn line_of(&self, at: usize) -> usize {
        let after = self.lines.iter().position(|line| line.start() > at);
        after.unwrap_or(self.lines.len()).saturating_sub(1)
    }

    /// Returns where the caret is at a place of the text: its distance from the left, and its lower
    /// and upper end.
    pub fn caret(&self, at: usize) -> [f32; 3] {
        let line = &self.lines[self.line_of(at)];
        let stop = line.stops().find(|(stop, _)| *stop >= at);
        let x = stop.map_or(line.right, |(_, x)| x);
        let [bottom, top] = self.sides(line);
        [x, bottom, top]
    }

    fn sides(&self, line: &Line) -> [f32; 2] {
        [
            line.baseline - self.descent * self.size,
            line.baseline + self.ascent * self.size,
        ]
    }

    /// Returns the left, bottom, right and top sides of the areas that a part of the text covers.
    pub fn areas(&self, from: usize, to: usize) -> Vec<[f32; 4]> {
        let lines = self.lines.iter().filter_map(|line| {
            let inside = |(at, _): &(usize, f32)| (from..=to).contains(at);
            let mut stops = line.stops().filter(inside).map(|(_, x)| x);
            let first = stops.next()?;
            let last = stops.next_back().unwrap_or(first);
            let [bottom, top] = self.sides(line);
            (last > first).then_some([first, bottom, last, top])
        });
        lines.collect()
    }

    /// Returns the place in the line above or below that is closest to `x`, or `None` if there is no
    /// such line.
    pub fn beside(&self, at: usize, is_down: bool, x: f32) -> Option<usize> {
        let line = self.line_of(at);
        let line = match is_down {
            true => line + 1,
            false => line.checked_sub(1)?,
        };
        self.lines.get(line).map(|line| self.nearest(line, x))
    }

    /// Returns where the line of a place of the text begins and ends.
    pub fn ends(&self, at: usize) -> [usize; 2] {
        let line = &self.lines[self.line_of(at)];
        let last = self.stops(line).map(|(at, _)| at).max();
        [line.start(), last.unwrap_or(line.end)]
    }

    /// Returns how far the text has to be moved to the right and up to show the caret at a place of
    /// it, if it has been moved by `old` until now.
    pub fn scrolled(&self, at: usize, old: [f32; 2]) -> [f32; 2] {
        let [x, bottom, top] = self.caret(at);
        let [left, low, right, high] = self.room;
        // No farther than it takes, and never beyond the ends of the text.
        let end = self.lines.iter().map(|line| line.right).fold(0.0, f32::max);
        let least = (right - end).min(0.0);
        let across = old[0]
            .clamp(least, 0.0)
            .clamp(left - x, (right - x).max(left - x));
        let last = self.lines.last().map_or(0.0, |line| self.sides(line)[0]);
        let most = (low - last).max(0.0);
        let up = match self.is_multiline {
            true => {
                let up = old[1].clamp(0.0, most);
                up.clamp((low - bottom).min(high - top), (high - top).max(0.0))
            }
            false => 0.0,
        };
        [across.min(0.0), up]
    }
}

/// Returns the letters of `text` with the font that has each of them. One font is used for all of
/// them if that is possible.
fn loose(text: &str, faces: &[&Face], is_password: bool) -> Vec<Loose> {
    let shown = |c: char| match c {
        _ if is_password => '*',
        '\n' | '\t' => ' ',
        c => c,
    };
    let has_all = |face: &Face| text.chars().map(shown).all(|c| c == ' ' || face.has(c));
    let only = faces.iter().position(|face| has_all(face));
    let letters = text.char_indices().map(|(at, original)| {
        let c = shown(original);
        let own = || {
            let found = faces.iter().position(|face| face.has(c));
            // There is nothing to see of a space.
            found.or((c == ' ').then_some(0))
        };
        let face = only.or_else(own);
        Loose {
            at,
            c,
            face,
            width: face.map_or(BOX, |face| faces[face].width(c)),
        }
    });
    letters.collect()
}

/// Breaks a text into lines that are no wider than `width`, in shares of the size of its letters.
/// Returns each of them with its end, which does not count the character that ends it.
fn wrapped(letters: &[Loose], text: &str, width: f32) -> Vec<(Vec<Loose>, usize)> {
    let mut lines = Vec::new();
    let bytes = text.as_bytes();
    let (mut start, mut x, mut nth) = (0, 0.0, 0);
    // Where the line could end, after a space.
    let mut after_space = None;
    while let Some(letter) = letters.get(nth) {
        if bytes[letter.at] == b'\n' {
            lines.push((letters[start..nth].to_vec(), letter.at));
            (start, x, after_space) = (nth + 1, 0.0, None);
        } else if x + letter.width > width && letter.c != ' ' && nth > start {
            let end = after_space.unwrap_or(nth);
            lines.push((letters[start..end].to_vec(), letters[end].at));
            (start, x, after_space, nth) = (end, 0.0, None, end);
            continue;
        } else {
            x += letter.width;
            if letter.c == ' ' {
                after_space = Some(nth + 1);
            }
        }
        nth += 1;
    }
    lines.push((letters[start..].to_vec(), text.len()));
    lines
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use super::*;
    use crate::form::FieldValue;
    use crate::form::face::Reader;

    const SIZE: f32 = 10.0;

    fn field(is_multiline: bool, cells: Option<u32>) -> Field {
        Field {
            name: Arc::default(),
            label: Arc::default(),
            kind: FieldKind::Text {
                is_multiline,
                is_password: false,
                max_len: cells,
                is_comb: cells.is_some(),
                scrolls: true,
            },
            value: FieldValue::text(""),
            is_locked: false,
            is_required: false,
            widgets: Vec::new(),
            is_in_unison: false,
            had_value: false,
            is_undrawn: false,
            has_drawn_text: false,
            spare: Vec::new(),
            nodes: Vec::new(),
        }
    }

    /// Arranges text in Courier, whose letters are all 6 wide at 10 points.
    fn arranged(field: &Field, style: &Style, text: &str) -> Layout {
        let reader = Reader::new();
        let faces = [&reader.standard(8), &reader.standard(0)];
        Layout::new(field, style, &faces, text)
    }

    fn lines(layout: &Layout, text: &str) -> Vec<String> {
        let line = |line: &Line| text[line.start()..line.end].to_owned();
        layout.lines.iter().map(line).collect()
    }

    #[test]
    fn text_of_one_line_goes_where_it_is_aligned() {
        let (field, mut look) = (field(false, None), Style::plain(104.0, 20.0, SIZE));
        for (align, x) in [
            (Align::Left, 2.0),
            (Align::Center, 43.0),
            (Align::Right, 84.0),
        ] {
            look.align = align;
            let layout = arranged(&field, &look, "abc");
            assert_eq!(layout.caret(0)[0], x, "{align:?}");
            assert_eq!(layout.caret(3)[0], x + 18.0);
            assert_eq!(layout.offset_at(x + 7.0, 5.0), 1);
            // In the middle from top to bottom.
            let [_, bottom, top] = layout.caret(0);
            assert!((bottom + top - 20.0).abs() < 0.001);
            assert!(!layout.is_overfull);
        }
        // Too much text begins at the left whatever the field says, and umlauts are two bytes.
        let layout = arranged(&field, &look, &"ü".repeat(40));
        assert!(layout.is_overfull);
        assert_eq!((layout.caret(0)[0], layout.caret(4)[0]), (2.0, 14.0));
        assert_eq!(layout.offset_at(13.0, 0.0), 4);
    }

    #[test]
    fn long_text_is_broken_after_spaces() {
        let (field, look) = (field(true, None), Style::plain(64.0, 80.0, SIZE));
        let text = "one two three\n\nabcdefghijklm x ";
        let layout = arranged(&field, &look, text);
        assert_eq!(
            lines(&layout, text),
            ["one two ", "three", "", "abcdefghij", "klm x "]
        );
        // The place where a line is broken belongs to the one below.
        let (first, second) = (layout.caret(7), layout.caret(8));
        assert!(second[0] == 2.0 && second[2] < first[2]);
        assert_eq!((layout.ends(3), layout.ends(9)), ([0, 7], [8, 13]));
        assert_eq!(layout.ends(14), [14, 14]);
        assert_eq!(layout.beside(9, false, 100.0), Some(7));
        assert_eq!(layout.beside(9, true, 50.0), Some(14));
        assert_eq!(layout.beside(0, false, 0.0), None);
        assert_eq!(layout.areas(4, 10).len(), 2);
        assert_eq!(layout.offset_at(0.0, -500.0), 25);
    }

    #[test]
    fn the_size_depends_on_the_room_if_the_form_says_so() {
        let (one, many) = (field(false, None), field(true, None));
        let short = arranged(&one, &Style::plain(200.0, 20.0, 0.0), "abc").size;
        assert!((12.0..18.0).contains(&short), "{short}");
        // It has to fit, but stays readable.
        let long = arranged(&one, &Style::plain(200.0, 20.0, 0.0), &"m".repeat(40));
        assert!(long.size < 8.5 && !long.is_overfull);
        let longer = arranged(&one, &Style::plain(200.0, 20.0, 0.0), &"m".repeat(400));
        assert!(longer.size == LEAST && longer.is_overfull);
        let look = Style::plain(100.0, 60.0, 0.0);
        assert_eq!(arranged(&many, &look, "abc").size, USUAL);
        let much = arranged(&many, &look, &"word ".repeat(30));
        assert!(much.size < USUAL && !much.is_overfull);
    }

    #[test]
    fn every_letter_has_its_cell() {
        let (field, mut look) = (field(false, Some(5)), Style::plain(100.0, 20.0, SIZE));
        let layout = arranged(&field, &look, "ab");
        // In the middle of a cell that is 20 wide.
        assert_eq!((layout.caret(0)[0], layout.caret(1)[0]), (7.0, 27.0));
        assert_eq!(layout.caret(2)[0], 40.0);
        look.align = Align::Right;
        assert_eq!(arranged(&field, &look, "ab").caret(0)[0], 67.0);
        // One too many, and still nothing is beside the field.
        let layout = arranged(&field, &look, "abcdef");
        assert!(layout.is_overfull);
        let places: Vec<f32> = (0..6).map(|at| layout.caret(at)[0]).collect();
        assert!(places[0] > 0.0 && places[5] + 0.6 * layout.size < 100.0);
        assert!(
            places
                .windows(2)
                .all(|two| two[1] - two[0] > 0.6 * layout.size)
        );
    }

    #[test]
    fn one_font_is_used_if_it_has_everything() {
        let reader = Reader::new();
        let (signs, latin) = (reader.standard(12), reader.standard(0));
        let faces = |text: &str| -> Vec<Option<usize>> {
            let layout = Layout::new(
                &field(false, None),
                &Style::plain(100.0, 20.0, SIZE),
                &[&signs, &latin],
                text,
            );
            layout.lines[0].letters.iter().map(|l| l.face).collect()
        };
        assert_eq!(faces("✔"), [Some(0)]);
        assert_eq!(faces("a b"), [Some(1); 3]);
        assert_eq!(faces("✔a"), [Some(0), Some(1)]);
        // None of them has this one.
        assert_eq!(faces("aжb"), [Some(1), None, Some(1)]);
    }

    #[test]
    fn the_caret_stays_in_view() {
        let look = Style::plain(64.0, 20.0, SIZE);
        let text = "a".repeat(30);
        let layout = arranged(&field(false, None), &look, &text);
        let end = layout.scrolled(30, [0.0; 2]);
        assert!((layout.caret(30)[0] + end[0] - 62.0).abs() < 0.001);
        // Going back a little moves nothing, and going to the start moves all.
        assert_eq!(layout.scrolled(28, end), end);
        assert_eq!(layout.scrolled(0, end), [0.0, 0.0]);
        let look = Style::plain(64.0, 30.0, SIZE);
        let text = "a\n".repeat(10);
        let layout = arranged(&field(true, None), &look, &text);
        let down = layout.scrolled(20, [0.0; 2]);
        assert!(down[1] > 0.0 && layout.caret(20)[1] + down[1] >= 1.99);
        assert_eq!(layout.scrolled(0, down), [0.0, 0.0]);
    }
}
