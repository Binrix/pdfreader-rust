//! Page text and its grouping into words and lines.

use std::ops::Range;

use crate::{Point, Rect};

/// Same line only while directions differ by less than about 18 degrees.
const SAME_DIRECTION: f32 = 0.95;
/// Baselines further apart than this many font sizes start a new line;
/// superscripts and subscripts stay below it.
const LINE_OFFSET: f32 = 0.5;
/// A gap wider than this many font sizes separates words. Tightly justified
/// TeX lines shrink spaces to 0.2 em, kerning stays below 0.1 em.
const WORD_GAP: f32 = 0.12;
/// Moving back further than this many font sizes starts a new line.
const LINE_BACKTRACK: f32 = 1.0;
/// Overlapping more than this many font sizes starts a new word.
const WORD_OVERLAP: f32 = 0.5;

/// One character of a page, in content-stream order.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TextChar {
    /// The Unicode character; U+FFFD if the font gives no mapping.
    pub c: char,
    /// Index into [`PageText::runs`].
    pub run: u32,
    /// Box of the glyph, using a fixed ascent and descent because hayro does
    /// not expose font metrics.
    pub bbox: Rect,
    /// Start of the character on the baseline.
    pub origin: Point,
    /// Advance along the run's direction, in points.
    pub advance: f32,
}

/// Characters shown by one text operator (`Tj`, `TJ`, `'`, `"`).
#[derive(Debug, Clone, PartialEq)]
pub struct TextRun {
    /// Range in [`PageText::chars`].
    pub chars: Range<usize>,
    pub bbox: Rect,
    /// Height of one em in points, after all transforms.
    pub font_size: f32,
    /// Unit vector along the reading direction; `(1.0, 0.0)` for upright text.
    pub direction: (f32, f32),
    /// The font is written top to bottom.
    pub vertical: bool,
    /// `false` for text drawn invisibly, such as the OCR layer of a scan.
    pub visible: bool,
}

/// Characters between two word breaks. Whitespace is never part of a word.
#[derive(Debug, Clone, PartialEq)]
pub struct Word {
    /// Range in [`PageText::chars`].
    pub chars: Range<usize>,
    pub bbox: Rect,
}

/// Words on a common baseline, in content-stream order.
#[derive(Debug, Clone, PartialEq)]
pub struct Line {
    /// Range in [`PageText::words`].
    pub words: Range<usize>,
    pub bbox: Rect,
}

/// The text of one page.
///
/// Characters keep the order of the content stream, which is the reading
/// order in most generated PDFs. Words and lines are contiguous ranges of it.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct PageText {
    /// Size of the visible page in points.
    pub width: f32,
    pub height: f32,
    pub chars: Vec<TextChar>,
    pub runs: Vec<TextRun>,
    pub words: Vec<Word>,
    pub lines: Vec<Line>,
}

impl PageText {
    /// Builds a page from characters and runs and groups them into words and lines.
    ///
    /// # Panics
    ///
    /// Panics if a character refers to a run that does not exist.
    pub fn new(width: f32, height: f32, chars: Vec<TextChar>, runs: Vec<TextRun>) -> Self {
        let (words, lines) = group(&chars, &runs);
        Self {
            width,
            height,
            chars,
            runs,
            words,
            lines,
        }
    }

    /// Returns the text of a word.
    ///
    /// # Panics
    ///
    /// Panics if `word` is out of range.
    pub fn word_text(&self, word: usize) -> String {
        self.chars[self.words[word].chars.clone()]
            .iter()
            .map(|c| c.c)
            .collect()
    }

    /// Returns the page text with words separated by spaces and lines by newlines.
    pub fn text(&self) -> String {
        let mut out = String::new();
        for (i, line) in self.lines.iter().enumerate() {
            if i > 0 {
                out.push('\n');
            }
            for (j, word) in self.words[line.words.clone()].iter().enumerate() {
                if j > 0 {
                    out.push(' ');
                }
                out.extend(self.chars[word.chars.clone()].iter().map(|c| c.c));
            }
        }
        out
    }

    /// Returns whether the font gives no mapping for most of the characters, so
    /// that a search misses text that is there to see.
    pub fn is_mostly_unknown(&self) -> bool {
        let words = || self.words.iter().flat_map(|w| &self.chars[w.chars.clone()]);
        let unknown = words().filter(|c| c.c == '\u{FFFD}').count();
        unknown * 2 > words().count()
    }

    /// Returns the index of the character whose box contains `p`.
    pub fn char_at(&self, p: Point) -> Option<usize> {
        self.chars
            .iter()
            .position(|c| !c.c.is_whitespace() && c.bbox.contains(p))
    }

    /// Returns one rectangle per line covering the characters in `chars`,
    /// ready to draw as a selection or highlight.
    pub fn rects(&self, chars: Range<usize>) -> Vec<Rect> {
        let mut out = Vec::new();
        let first_line = self
            .lines
            .partition_point(|l| self.line_chars(l).end <= chars.start);
        for line in &self.lines[first_line..] {
            if self.line_chars(line).start >= chars.end {
                break;
            }
            let mut rect: Option<Rect> = None;
            for word in &self.words[line.words.clone()] {
                let from = word.chars.start.max(chars.start);
                let to = word.chars.end.min(chars.end);
                for c in self.chars.get(from..to).unwrap_or_default() {
                    rect = Some(rect.map_or(c.bbox, |r| r.union(c.bbox)));
                }
            }
            out.extend(rect);
        }
        out
    }

    fn line_chars(&self, line: &Line) -> Range<usize> {
        let start = self.words[line.words.start].chars.start;
        let end = self.words[line.words.end - 1].chars.end;
        start..end
    }
}

struct LineState {
    direction: (f32, f32),
    previous: char,
    /// Where the previous character ended on the baseline.
    end: Point,
    font_size: f32,
}

fn group(chars: &[TextChar], runs: &[TextRun]) -> (Vec<Word>, Vec<Line>) {
    let mut words: Vec<Word> = Vec::new();
    let mut lines: Vec<Line> = Vec::new();
    let mut line: Option<LineState> = None;
    let mut line_first_word = 0;
    let mut word: Option<Word> = None;

    let finish_word = |word: &mut Option<Word>, words: &mut Vec<Word>| {
        words.extend(word.take());
    };
    let finish_line = |first: usize, words: &[Word], lines: &mut Vec<Line>| {
        if let Some(bbox) = words[first..].iter().map(|w| w.bbox).reduce(Rect::union) {
            lines.push(Line {
                words: first..words.len(),
                bbox,
            });
        }
    };

    for (i, ch) in chars.iter().enumerate() {
        if ch.c.is_whitespace() {
            finish_word(&mut word, &mut words);
            continue;
        }
        let run = &runs[ch.run as usize];
        let direction = run.direction;
        let size = run.font_size.max(0.1);

        let mut new_word = false;
        if let Some(state) = &line {
            let (dx, dy) = (ch.origin.x - state.end.x, ch.origin.y - state.end.y);
            let (ux, uy) = state.direction;
            let gap = dx * ux + dy * uy;
            let offset = (ux * dy - uy * dx).abs();
            let same_direction = ux * direction.0 + uy * direction.1 > SAME_DIRECTION;
            let scale = size.max(state.font_size);
            if !same_direction || offset > LINE_OFFSET * scale || gap < -LINE_BACKTRACK * scale
            {
                finish_word(&mut word, &mut words);
                finish_line(line_first_word, &words, &mut lines);
                line_first_word = words.len();
                line = None;
            } else {
                // Chinese and Japanese put no spaces between words, so gaps there are letter spacing.
                let spaced = gap > WORD_GAP * scale && !(is_cjk(state.previous) && is_cjk(ch.c));
                new_word = spaced || gap < -WORD_OVERLAP * scale;
            }
        }
        if new_word {
            finish_word(&mut word, &mut words);
        }

        match &mut word {
            Some(w) => {
                w.chars.end = i + 1;
                w.bbox = w.bbox.union(ch.bbox);
            }
            None => {
                word = Some(Word {
                    chars: i..i + 1,
                    bbox: ch.bbox,
                });
            }
        }

        let end = Point {
            x: ch.origin.x + direction.0 * ch.advance,
            y: ch.origin.y + direction.1 * ch.advance,
        };
        match &mut line {
            Some(state) => {
                state.end = end;
                state.font_size = size;
                state.previous = ch.c;
            }
            None => {
                line = Some(LineState {
                    direction,
                    previous: ch.c,
                    end,
                    font_size: size,
                });
            }
        }
    }
    finish_word(&mut word, &mut words);
    finish_line(line_first_word, &words, &mut lines);
    (words, lines)
}

/// Returns `true` for Han ideographs, kana and their punctuation.
pub(crate) fn is_cjk(c: char) -> bool {
    matches!(
        u32::from(c),
        0x3000..=0x30FF
            | 0x31F0..=0x31FF
            | 0x3400..=0x4DBF
            | 0x4E00..=0x9FFF
            | 0xF900..=0xFAFF
            | 0xFF00..=0xFFEF
            | 0x2_0000..=0x3_134F
    )
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// Lays out `lines` in a 10-point font with 0.5 em per character,
    /// one line every 14 points, as one run per line.
    pub(crate) fn page(lines: &[&str]) -> PageText {
        let mut chars = Vec::new();
        let mut runs = Vec::new();
        for (row, text) in lines.iter().enumerate() {
            let start = chars.len();
            let y = 20.0 + 14.0 * row as f32;
            for (col, c) in text.chars().enumerate() {
                let x = 10.0 + 5.0 * col as f32;
                chars.push(TextChar {
                    c,
                    run: runs.len() as u32,
                    bbox: Rect {
                        x0: x,
                        y0: y - 8.0,
                        x1: x + 5.0,
                        y1: y + 2.0,
                    },
                    origin: Point { x, y },
                    advance: 5.0,
                });
            }
            runs.push(TextRun {
                chars: start..chars.len(),
                bbox: Rect::default(),
                font_size: 10.0,
                direction: (1.0, 0.0),
                vertical: false,
                visible: true,
            });
        }
        PageText::new(200.0, 200.0, chars, runs)
    }

    #[test]
    fn splits_words_at_spaces_and_lines_at_baselines() {
        let p = page(&["Hello  world", "second line"]);
        assert_eq!(p.text(), "Hello world\nsecond line");
        assert_eq!(p.words.len(), 4);
        assert_eq!(p.lines.len(), 2);
        assert_eq!(p.word_text(1), "world");
        assert_eq!(p.lines[1].bbox.y0, 26.0);
    }

    #[test]
    fn splits_words_at_gaps_without_space_characters() {
        let mut p = page(&["abcdef"]);
        // Shift "def" right by 3 points, like a TJ kerning of -300 at 10 pt.
        for c in &mut p.chars[3..] {
            c.origin.x += 3.0;
            c.bbox.x0 += 3.0;
            c.bbox.x1 += 3.0;
        }
        let p = PageText::new(p.width, p.height, p.chars, p.runs);
        assert_eq!(p.text(), "abc def");
    }

    #[test]
    fn keeps_kerned_and_superscript_characters_in_the_word() {
        let mut p = page(&["x2y"]);
        p.chars[1].origin.x -= 0.5;
        p.chars[1].origin.y -= 3.5;
        let p = PageText::new(p.width, p.height, p.chars, p.runs);
        assert_eq!(p.text(), "x2y");
    }

    #[test]
    fn letter_spaced_cjk_stays_one_word() {
        let mut p = page(&["縦書き ab"]);
        for (i, c) in p.chars.iter_mut().enumerate() {
            c.origin.x += 3.0 * i as f32;
        }
        let p = PageText::new(p.width, p.height, p.chars, p.runs);
        assert_eq!(p.text(), "縦書き a b");
    }

    #[test]
    fn moving_back_starts_a_new_line() {
        let mut p = page(&["right", "left"]);
        // Put "left" on the same baseline as "right" but before it.
        for c in &mut p.chars[5..] {
            c.origin.y -= 14.0;
            c.origin.x -= 40.0;
        }
        let p = PageText::new(p.width, p.height, p.chars, p.runs);
        assert_eq!(p.lines.len(), 2);
    }

    #[test]
    fn rects_cover_one_box_per_line() {
        let p = page(&["one two", "three"]);
        let rects = p.rects(4..10);
        assert_eq!(rects.len(), 2);
        assert_eq!((rects[0].x0, rects[0].x1), (30.0, 45.0));
        assert_eq!((rects[1].x0, rects[1].x1), (10.0, 25.0));
    }

    #[test]
    fn a_few_unknown_characters_do_not_make_a_page_unreadable() {
        assert!(!page(&[]).is_mostly_unknown());
        assert!(!page(&["\u{FFFD} item", "\u{FFFD} item"]).is_mostly_unknown());
        assert!(page(&["5", "\u{FFFD}\u{FFFD} \u{FFFD}"]).is_mostly_unknown());
    }

    #[test]
    fn char_at_finds_the_character_under_a_point() {
        let p = page(&["abc"]);
        assert_eq!(p.char_at(Point { x: 17.0, y: 18.0 }), Some(1));
        assert_eq!(p.char_at(Point { x: 17.0, y: 40.0 }), None);
    }
}
