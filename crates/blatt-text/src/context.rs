//! The text around the matches of a search, as somebody would read it aloud.

use std::mem::size_of_val;
use std::ops::Range;

use crate::layout::PageText;
use crate::search::{BREAK, Folded, OPTIONAL_HYPHEN, SOFT_HYPHEN, SearchQuery};
use crate::search_text::SearchText;

/// So many dots in a row lead the eye to a page number, or are a line to write on.
const LEADER: usize = 4;

/// The text of a page in one line, and where the matches of a search are in it.
///
/// Unlike in a [`SearchText`], letters look like they do on the page. A list of matches
/// shows a piece of the text around each of them.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct MatchedText {
    text: Box<str>,
    /// Bytes in `text`.
    matches: Box<[Range<u32>]>,
}

impl MatchedText {
    /// Returns the whole text, with one blank between words and between lines.
    ///
    /// It has no control characters. What the font gives no meaning is a single
    /// U+FFFD, however many characters that are, and a dotted line is a single “…”. A word that is hyphenated at the end of a
    /// line is in one piece. As nothing tells whether a plain hyphen there belongs to the
    /// word, it stays before a capital letter and where the query has it.
    pub fn text(&self) -> &str {
        &self.text
    }

    /// Returns where a match is in [`text`](Self::text), in bytes.
    ///
    /// The matches count as in [`SearchText::find`].
    pub fn range(&self, index: usize) -> Option<Range<usize>> {
        let range = self.matches.get(index)?;
        Some(range.start as usize..range.end as usize)
    }

    /// Returns the memory this takes, in bytes.
    pub fn size(&self) -> usize {
        size_of_val(self) + size_of_val(&*self.text) + size_of_val(&*self.matches)
    }
}

impl PageText {
    /// Searches the page and returns its text together with the matches.
    pub fn matched(&self, query: &SearchQuery) -> MatchedText {
        let folded = Folded::new(self);
        let search = SearchText::pack(self, &folded);
        let found: Vec<Range<usize>> = search.find(query).map(|m| m.chars).collect();
        let (text, places) = self.readable(&folded, |char| {
            let next = found.partition_point(|m| m.end <= char);
            query.has_hyphen() && found.get(next).is_some_and(|m| m.contains(&char))
        });
        let place = |m: &Range<usize>| {
            let start = places[m.start].start;
            start..places[m.end - 1].end.max(start)
        };
        MatchedText {
            matches: found.iter().map(place).collect(),
            text: text.into(),
        }
    }

    /// Returns the readable text and which bytes each character of `folded` has become.
    ///
    /// `keeps_hyphen` tells whether the hyphen at the end of a line that is this character
    /// of `folded` has to stay.
    fn readable(
        &self,
        folded: &Folded,
        keeps_hyphen: impl Fn(usize) -> bool,
    ) -> (String, Vec<Range<u32>>) {
        let mut out = String::with_capacity(folded.text.len());
        let mut places: Vec<Range<u32>> = Vec::with_capacity(folded.chars.len());
        let mut lines = folded.line_starts.iter().copied().peekable();
        let original = |&index: &u32| self.chars[index as usize].c;
        let mut leader = 0..0;
        for c in folded.text.chars() {
            if c == BREAK {
                let is_in_leader = leader.start < places.len() && places.len() < leader.end;
                if !is_in_leader && !out.is_empty() && !out.ends_with(' ') {
                    out.push(' ');
                }
                continue;
            }
            let char = places.len();
            let index = folded.chars[char];
            // Some characters become two when they are folded.
            if char > 0 && folded.chars[char - 1] == index {
                places.push(places[char - 1].clone());
                continue;
            }
            let start = out.len() as u32;
            if matches!(c, '.' | '_') && char >= leader.end {
                let rest = folded.chars[char..].iter().map(original);
                let count = rest.take_while(|&other| other == c).count();
                if count >= LEADER {
                    leader = char..char + count;
                    out.push('…');
                }
            }
            if leader.contains(&char) {
                let start = out.len() as u32 - '…'.len_utf8() as u32;
                places.push(start..out.len() as u32);
                continue;
            }
            let original = original(&index);
            if c == OPTIONAL_HYPHEN {
                while lines.next_if(|&line| line as usize <= char).is_some() {}
                let ends_line = lines.peek() == Some(&(char as u32 + 1));
                let next = folded.chars.get(char + 1);
                let next = next.map(|&next| self.chars[next as usize].c);
                let joins = ends_line
                    && !keeps_hyphen(char)
                    && next.is_some_and(|next| {
                        original == SOFT_HYPHEN && next.is_alphanumeric() || next.is_lowercase()
                    });
                if !joins {
                    out.push('-');
                }
            } else if is_unreadable(original) {
                if !out.ends_with(char::REPLACEMENT_CHARACTER) {
                    out.push(char::REPLACEMENT_CHARACTER);
                }
            } else if !is_direction(original) {
                out.push(original);
            }
            places.push(start..out.len() as u32);
        }
        if out.ends_with(' ') {
            out.pop();
        }
        (out, places)
    }
}

/// Returns whether `c` says nothing about what is there to see.
///
/// Broken fonts name control characters, and symbol fonts characters for private use.
fn is_unreadable(c: char) -> bool {
    let is_private = matches!(c, '\u{E000}'..='\u{F8FF}' | '\u{F0000}'..='\u{10FFFF}');
    c == char::REPLACEMENT_CHARACTER || c.is_control() || is_private
}

/// Returns whether `c` only tells in which direction to write, which would turn around
/// whatever else is in the same line.
fn is_direction(c: char) -> bool {
    matches!(c, '\u{061C}' | '\u{200E}' | '\u{200F}' | '\u{202A}'..='\u{202E}' | '\u{2066}'..='\u{2069}')
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::layout::tests::page;

    /// Returns the readable text of `lines`, with brackets around the matches of `query`.
    fn read(lines: &[&str], query: &str) -> String {
        let page = page(lines);
        let query = SearchQuery::new(query).unwrap();
        let matched = page.matched(&query);
        let count = SearchText::new(&page).find(&query).count();
        assert_eq!(matched.matches.len(), count);
        let mut out = matched.text().to_owned();
        for range in (0..count).rev().map(|i| matched.range(i).unwrap()) {
            out.insert(range.end, ']');
            out.insert(range.start, '[');
        }
        out
    }

    #[test]
    fn text_looks_as_on_the_page() {
        let lines = ["Über  ALLE \u{201E}Wörter\u{201C}", "in Größe 7"];
        assert_eq!(
            read(&lines, "wörter\" IN"),
            "Über ALLE \u{201E}[Wörter\u{201C} in] Größe 7"
        );
        assert_eq!(read(&lines, "nothing").matches('[').count(), 0);
        assert_eq!(read(&[], "x"), "");
    }

    #[test]
    fn words_divided_at_a_line_end_are_in_one_piece() {
        assert_eq!(
            read(&["Silben-", "trennung"], "silbentrennung"),
            "[Silbentrennung]"
        );
        assert_eq!(
            read(&["eine Silben-", "trennung"], "eine"),
            "[eine] Silbentrennung"
        );
        assert_eq!(
            read(&["Silben\u{AD}", "trennung"], "silben"),
            "[Silben]trennung"
        );
        assert_eq!(read(&["縦書", "きの"], "縦書き"), "[縦書き]の");
    }

    #[test]
    fn hyphens_that_belong_to_the_word_stay() {
        assert_eq!(
            read(&["well-", "known, ex-", "Wife"], "well-known"),
            "[well-known], ex-Wife"
        );
        assert_eq!(
            read(&["COVID-", "19 and 5 -", "7"], "covid"),
            "[COVID]-19 and 5 - 7"
        );
        // Fonts often pass off plain hyphens as soft ones.
        assert_eq!(read(&["so\u{AD}called"], "called"), "so-[called]");
        assert_eq!(read(&["Binde-", "Strich"], "bindestrich"), "[Binde-Strich]");
    }

    #[test]
    fn unreadable_characters_do_not_fill_the_line() {
        let lines = ["\u{1}\u{FFFD}\u{F0B7} item\u{0}\u{202E}s"];
        assert_eq!(read(&lines, "item"), "\u{FFFD} [item]\u{FFFD}s");
        assert_eq!(read(&["\u{200B}", "a"], "a"), "[a]");
    }

    #[test]
    fn dotted_lines_are_short() {
        let lines = ["Tax . . . . . . 26 4", "Name ______, etc... a.b.c.d"];
        assert_eq!(read(&lines, "26"), "Tax … [26] 4 Name …, etc... a.b.c.d");
        assert_eq!(read(&["1 ....", ".... 2"], "2"), "1 … [2]");
        assert_eq!(read(&["......."], "x"), "…");
        // Whoever searches for dots gets them, though all in the same place.
        let page = page(&["a ....."]);
        let matched = page.matched(&SearchQuery::new(".").unwrap());
        assert_eq!(matched.matches.len(), 5);
        assert_eq!(&matched.text()[matched.range(4).unwrap()], "…");
    }

    #[test]
    fn characters_that_fold_to_two_are_there_once() {
        assert_eq!(
            read(&["\u{130}stanbul x"], "\u{130}stan"),
            "[\u{130}stan]bul x"
        );
    }
}
