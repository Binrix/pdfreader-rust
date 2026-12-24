//! Cuts out what a list shows of the text around a match.

use std::ops::Range;

/// Lines in a row of the list.
const LINES: f32 = 2.0;
/// Share of the first line that may come before the match, so that the match begins in the
/// first line or, if it does not fit there, in the second.
const BEFORE: f32 = 0.6;
/// Share of the lines that gets filled. The last word of a line may not fit.
const FILLED: f32 = 0.9;

/// A match and some of the text around it.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Snippet {
    pub before: String,
    pub hit: String,
    pub after: String,
}

impl Snippet {
    /// Cuts out as much of `text` around the bytes `hit` as fits in a row.
    ///
    /// `line` is how wide a line is, in font sizes.
    ///
    /// # Panics
    ///
    /// Panics if `hit` is not a range of characters in `text`.
    pub fn new(text: &str, hit: Range<usize>, line: f32) -> Self {
        let (before, rest) = (&text[..hit.start], &text[hit.end..]);
        let hit = &text[hit];
        let mut room = LINES * FILLED * line;

        let start = first_fitting(before, (BEFORE * line).min(room));
        let mut out = Self::default();
        let before = &before[start..];
        // The text can have one there itself.
        if start > 0 && !before.starts_with('…') {
            out.before.push('…');
        }
        out.before.push_str(before);
        room -= width(&out.before);

        let shown = last_fitting(hit, room);
        out.hit.push_str(&hit[..shown]);
        if shown < hit.len() {
            out.hit.push('…');
            return out;
        }
        room -= width(hit);

        let end = last_fitting(rest, room);
        out.after.push_str(&rest[..end]);
        if end < rest.len() && !out.after.ends_with('…') {
            out.after.push('…');
        }
        out
    }
}

/// Returns where the longest end of `text` starts that is at most `room` wide, at the start of a
/// word if there is one.
fn first_fitting(text: &str, mut room: f32) -> usize {
    let mut fits = text.len();
    let mut word = None;
    for (at, c) in text.char_indices().rev() {
        room -= width_of(c);
        if room < 0.0 {
            return word.unwrap_or(fits);
        }
        if c == ' ' {
            word = Some(at + 1);
        }
        if !is_combining(c) {
            fits = at;
        }
    }
    0
}

/// Returns where the longest start of `text` ends that is at most `room` wide, at the end of a
/// word if there is one.
fn last_fitting(text: &str, mut room: f32) -> usize {
    let mut fits = 0;
    let mut word = None;
    for (at, c) in text.char_indices() {
        if !is_combining(c) {
            fits = at;
        }
        room -= width_of(c);
        if room < 0.0 {
            return word.unwrap_or(fits);
        }
        if c == ' ' {
            word = Some(at);
        }
    }
    text.len()
}

fn width(text: &str) -> f32 {
    text.chars().map(width_of).sum()
}

/// Returns roughly how wide a character is, in font sizes.
///
/// Only the GUI knows the font. It breaks and cuts the lines itself, so all that depends on
/// this is where the text begins and ends.
fn width_of(c: char) -> f32 {
    match c {
        _ if is_combining(c) => 0.0,
        ' ' | '.' | ',' | ':' | ';' | '\'' | '|' | '!' | 'i' | 'j' | 'l' | 'I' => 0.27,
        'f' | 'r' | 't' | '(' | ')' | '-' | '/' => 0.36,
        'm' | 'w' | 'M' | 'W' | '…' | '—' => 0.88,
        _ if c.is_uppercase() => 0.64,
        // From here on most characters are Chinese, Japanese or Korean.
        '\u{1100}'.. => 1.0,
        _ => 0.52,
    }
}

/// Returns whether `c` is drawn on top of the character before it.
fn is_combining(c: char) -> bool {
    matches!(c, '\u{300}'..='\u{36F}' | '\u{483}'..='\u{489}' | '\u{591}'..='\u{5BD}'
        | '\u{64B}'..='\u{65F}' | '\u{93A}'..='\u{94F}' | '\u{E31}' | '\u{E34}'..='\u{E3A}'
        | '\u{E47}'..='\u{E4E}' | '\u{1AB0}'..='\u{1AFF}' | '\u{1DC0}'..='\u{1DFF}'
        | '\u{20D0}'..='\u{20FF}' | '\u{3099}' | '\u{309A}' | '\u{FE00}'..='\u{FE2F}')
}

#[cfg(test)]
mod tests {
    use super::*;

    const TEXT: &str = "The quick brown fox jumps over the lazy dog and runs away from it again";

    fn cut(text: &str, hit: &str, line: f32) -> [String; 3] {
        let start = text.find(hit).unwrap();
        let s = Snippet::new(text, start..start + hit.len(), line);
        [s.before, s.hit, s.after]
    }

    #[test]
    fn a_short_text_is_shown_whole() {
        assert_eq!(
            cut("a small world", "small", 40.0),
            ["a ", "small", " world"]
        );
        assert_eq!(cut("all", "all", 40.0), ["", "all", ""]);
    }

    #[test]
    fn a_long_text_is_cut_between_words() {
        let [before, hit, after] = cut(TEXT, "jumps", 12.0);
        assert_eq!((before.as_str(), hit.as_str()), ("…brown fox ", "jumps"));
        assert_eq!(after, " over the lazy dog and runs…");
    }

    #[test]
    fn the_match_begins_in_the_first_line_or_the_next() {
        let word = "x".repeat(300);
        let texts = [
            format!("{word} {word}needle{word}"),
            format!("{} needle {}", "WWW ".repeat(50), "WWW ".repeat(50)),
            format!("{}needle{}", "縦書きの".repeat(50), "縦書きの".repeat(50)),
            format!("{}needle", "e\u{301}".repeat(200)),
        ];
        for text in &texts {
            for line in [6.0, 10.0, 25.0] {
                let [before, hit, after] = cut(text, "needle", line);
                assert_eq!(hit, "needle", "{line}");
                assert!(width(&before) <= BEFORE * line + 1.0, "{before} at {line}");
                let all = width(&before) + width(&hit) + width(&after);
                assert!(all <= LINES * line, "{before}{hit}{after} at {line}");
            }
        }
    }

    #[test]
    fn a_match_that_is_too_long_is_cut_at_its_end() {
        let text = format!("before {} after", "many words ".repeat(20).trim_end());
        let hit = 7..text.len() - 6;
        let s = Snippet::new(&text, hit, 10.0);
        assert_eq!(s.before, "before ");
        assert!(s.hit.starts_with("many words many") && s.hit.ends_with('…'));
        assert_eq!(s.after, "");
    }

    #[test]
    fn characters_stay_in_one_piece() {
        let marks = "e\u{301}".repeat(200);
        let [_, _, after] = cut(&format!("a{marks}"), "a", 10.0);
        assert!(after.ends_with("\u{301}…"));
        let [before, ..] = cut(&format!("{marks}a"), "a", 10.0);
        assert!(before.starts_with("…e\u{301}"));
    }

    #[test]
    fn one_ellipsis_is_enough() {
        let words = "word ".repeat(20);
        let text = format!("{words}… a hit b … {words}");
        let [before, _, after] = cut(&text, "hit", 5.0);
        assert_eq!(before, "… a ");
        assert!(after.starts_with(" b … word") && !after.ends_with("……"));
    }

    #[test]
    fn no_width_is_too_small() {
        for line in [-3.0, 0.0, 0.1] {
            let [_, hit, _] = cut(TEXT, "jumps", line);
            assert!(hit.ends_with('…'));
        }
    }
}
