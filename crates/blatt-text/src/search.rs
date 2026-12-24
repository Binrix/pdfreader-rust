//! Case-insensitive search across word and line breaks.

use std::ops::Range;

use crate::Rect;
use crate::layout::{PageText, is_cjk};
use crate::search_text::SearchText;

/// A prepared search string.
///
/// Matching ignores case, treats any run of whitespace in the query as one
/// word or line break, and finds words hyphenated at a line end both with and
/// without the hyphen. Dashes match hyphens, ligatures match their letters, and
/// characters without width match nothing, in the query as well as on the page.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SearchQuery {
    pub(crate) needle: String,
}

impl SearchQuery {
    /// Prepares `text` for searching, or returns `None` if it is blank.
    pub fn new(text: &str) -> Option<Self> {
        let mut needle = String::new();
        let visible = text.chars().filter(|&c| !is_ignored(c) && c != SOFT_HYPHEN);
        for c in visible.flat_map(expand_ligature).flat_map(fold) {
            if c == ' ' {
                if !needle.is_empty() && !needle.ends_with(' ') {
                    needle.push(' ');
                }
            } else {
                needle.push(c);
            }
        }
        if needle.ends_with(' ') {
            needle.pop();
        }
        (!needle.is_empty()).then_some(Self { needle })
    }

    /// Returns whether there is a hyphen in the text, or a dash that counts as one.
    pub(crate) fn has_hyphen(&self) -> bool {
        self.needle.contains('-')
    }
}

/// One occurrence of a [`SearchQuery`] on a page.
#[derive(Debug, Clone, PartialEq)]
pub struct SearchMatch {
    /// Range in [`PageText::chars`], from the first to the last matched character.
    pub chars: Range<usize>,
    /// One rectangle per line, within 1/256 point of [`PageText::rects`].
    pub rects: Vec<Rect>,
}

impl PageText {
    /// Returns all non-overlapping matches of `query`, in text order.
    ///
    /// To search a page more than once, make a [`SearchText`] of it.
    pub fn find(&self, query: &SearchQuery) -> Vec<SearchMatch> {
        let folded = Folded::new(self);
        let text = SearchText::pack(self, &folded);
        text.find(query)
            .map(|m| {
                let chars = &folded.chars[m.chars.clone()];
                SearchMatch {
                    chars: chars[0] as usize..chars[chars.len() - 1] as usize + 1,
                    rects: m.rects().collect(),
                }
            })
            .collect()
    }
}

/// Separates words and lines in [`Folded::text`].
pub(crate) const BREAK: char = ' ';
/// Stands in [`Folded::text`] for a hyphen at a line end, or a soft hyphen: matches `-` or nothing.
pub(crate) const OPTIONAL_HYPHEN: char = SOFT_HYPHEN;

/// The text of a page as it is compared with a [`SearchQuery`].
#[derive(Default)]
pub(crate) struct Folded {
    pub text: String,
    /// For each character of `text` that is no break, its index in [`PageText::chars`].
    pub chars: Vec<u32>,
    /// Indices in `chars` where a new line begins.
    pub line_starts: Vec<u32>,
}

impl Folded {
    pub fn new(page: &PageText) -> Self {
        let mut out = Self {
            text: String::with_capacity(page.chars.len()),
            chars: Vec::with_capacity(page.chars.len()),
            line_starts: Vec::with_capacity(page.lines.len()),
        };
        for (l, line) in page.lines.iter().enumerate() {
            if l > 0 {
                let next = page.chars[page.words[line.words.start].chars.start].c;
                out.end_line(page, next);
            }
            let start = out.chars.len() as u32;
            if out.line_starts.last() != Some(&start) {
                out.line_starts.push(start);
            }
            for (w, word) in page.words[line.words.clone()].iter().enumerate() {
                if w > 0 {
                    out.push_break();
                }
                for i in word.chars.clone() {
                    let c = page.chars[i].c;
                    // A shortcut for most of the text, which needs none of the tables.
                    if c.is_ascii() {
                        out.push(c.to_ascii_lowercase(), i);
                    } else if c == SOFT_HYPHEN {
                        out.push(OPTIONAL_HYPHEN, i);
                    } else if !is_ignored(c) {
                        fold(c).for_each(|f| out.push(f, i));
                    }
                }
            }
        }
        out
    }

    fn push(&mut self, c: char, i: usize) {
        self.text.push(c);
        self.chars.push(i as u32);
    }

    /// Ends a word, unless nothing visible has come since the last break.
    fn push_break(&mut self) {
        if !self.text.ends_with(BREAK) {
            self.text.push(BREAK);
        }
    }

    /// Ends a line before one that begins with `next`.
    fn end_line(&mut self, page: &PageText, next: char) {
        // The word goes on after a soft hyphen, and fonts often pass off plain ones as such.
        let before_soft = self.text.strip_suffix(OPTIONAL_HYPHEN);
        if before_soft.is_some_and(|before| before.ends_with(char::is_alphanumeric))
            && next.is_alphanumeric()
        {
            return;
        }
        let last = self.chars.last().map(|&i| page.chars[i as usize].c);
        let last = last.filter(|_| !self.text.ends_with([BREAK, OPTIONAL_HYPHEN]));
        let before_hyphen = self.text.strip_suffix('-');
        match (last, before_hyphen) {
            (Some(last), Some(_)) if next.is_alphabetic() && !is_dash(last) => {
                self.text.pop();
                self.text.push(OPTIONAL_HYPHEN);
            }
            // Numbers are never hyphenated, so this hyphen or dash belongs to the text.
            (_, Some(before)) if next.is_numeric() && before.ends_with(char::is_alphanumeric) => {}
            // Chinese and Japanese lines break between any two characters.
            (Some(last), _) if is_cjk(last) && is_cjk(next) => {}
            _ => self.push_break(),
        }
    }
}

pub(crate) const SOFT_HYPHEN: char = '\u{AD}';

/// Returns whether `c` has no width and only controls where lines break or letters join.
fn is_ignored(c: char) -> bool {
    matches!(c, '\u{200B}'..='\u{200D}' | '\u{2060}' | '\u{FEFF}')
}

fn is_dash(c: char) -> bool {
    matches!(c, '\u{2013}' | '\u{2014}')
}

/// Returns the letters of a Latin ligature, and any other character as it is.
pub(crate) fn expand_ligature(c: char) -> impl Iterator<Item = char> {
    let letters = match c {
        '\u{FB00}' => "ff",
        '\u{FB01}' => "fi",
        '\u{FB02}' => "fl",
        '\u{FB03}' => "ffi",
        '\u{FB04}' => "ffl",
        '\u{FB05}' | '\u{FB06}' => "st",
        _ => "",
    };
    letters.chars().chain(letters.is_empty().then_some(c))
}

/// Lowercases `c` and maps typographic variants to the characters people type.
fn fold(c: char) -> impl Iterator<Item = char> {
    let c = match c {
        '\u{2018}' | '\u{2019}' | '\u{201A}' | '\u{2032}' => '\'',
        '\u{201C}' | '\u{201D}' | '\u{201E}' | '\u{2033}' => '"',
        '\u{2010}' | '\u{2011}' | '\u{2212}' => '-',
        c if is_dash(c) => '-',
        // The form of σ at the end of a word; capitals do not tell them apart.
        'ς' => 'σ',
        c if c.is_whitespace() => ' ',
        c => c,
    };
    c.to_lowercase()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::layout::tests::page;

    fn found(p: &PageText, query: &str) -> Vec<String> {
        p.find(&SearchQuery::new(query).unwrap())
            .iter()
            .map(|m| p.chars[m.chars.clone()].iter().map(|c| c.c).collect())
            .collect()
    }

    #[test]
    fn blank_queries_are_rejected() {
        assert_eq!(SearchQuery::new(" \t\n"), None);
        assert_eq!(SearchQuery::new(""), None);
    }

    #[test]
    fn ignores_case() {
        let p = page(&["Render the PAGE, then render again"]);
        assert_eq!(found(&p, "render"), ["Render", "render"]);
        assert_eq!(found(&p, "Page"), ["PAGE"]);
    }

    #[test]
    fn matches_across_line_breaks_and_extra_whitespace() {
        let p = page(&["the quick", "brown fox"]);
        let m = p.find(&SearchQuery::new("QUICK   brown").unwrap());
        assert_eq!(m.len(), 1);
        assert_eq!(m[0].chars, 4..14);
        assert_eq!(m[0].rects.len(), 2);
        assert_eq!(found(&p, "quickbrown"), Vec::<String>::new());
    }

    #[test]
    fn hyphen_at_line_end_is_optional() {
        let p = page(&["Silben-", "trennung und Bindestrich-", "Wörter"]);
        assert_eq!(found(&p, "silbentrennung").len(), 1);
        assert_eq!(found(&p, "silben-trennung").len(), 1);
        assert_eq!(found(&p, "Bindestrich-Wörter").len(), 1);
        assert_eq!(found(&p, "silben trennung").len(), 0);
    }

    #[test]
    fn a_soft_hyphen_joins_the_word_wherever_it_is() {
        for lines in [
            &["Silben\u{AD}", "trennung"][..],
            &["Silben\u{AD}trennung"],
            &["Silben\u{AD}", "tren\u{AD}", "nung"],
        ] {
            let p = page(lines);
            for query in ["silbentrennung", "Silben-trennung", "Silben\u{AD}trennung"] {
                let m = p.find(&SearchQuery::new(query).unwrap());
                assert_eq!(m.len(), 1, "{query} in {lines:?}");
                assert_eq!(m[0].chars, 0..p.chars.len());
                assert_eq!(m[0].rects.len(), lines.len());
            }
            assert_eq!(found(&p, "silben trennung").len(), 0);
        }
        // Many fonts call their plain hyphen a soft one.
        let p = page(&[
            "1914\u{AD}",
            "1918 oder \u{AD}",
            "auch nicht\u{AD}",
            "(nie)",
        ]);
        for query in ["1914-1918", "oder - auch", "nicht- (nie)"] {
            assert_eq!(found(&p, query).len(), 1, "{query}");
        }
    }

    #[test]
    fn cjk_lines_join_without_a_break() {
        let p = page(&["縦書", "きのテスト"]);
        assert_eq!(found(&p, "縦書き").len(), 1);
    }

    #[test]
    fn typographic_quotes_match_typed_ones() {
        let p = page(&["it\u{2019}s"]);
        assert_eq!(found(&p, "it's"), ["it\u{2019}s"]);
    }

    #[test]
    fn dashes_match_typed_hyphens() {
        for (text, query) in [
            ("1914\u{2013}1918", "1914-1918"),
            ("a\u{2014}b", "a-b"),
            ("2023-2025", "2023\u{2013}2025"),
        ] {
            assert_eq!(found(&page(&[text]), query), [text]);
        }
    }

    #[test]
    fn a_hyphen_before_a_number_at_a_line_end_stays() {
        for (lines, query) in [
            (["COVID-", "19"], "covid-19"),
            (["2019-", "2020"], "2019-2020"),
            (["1914\u{2013}", "1918"], "1914-1918"),
        ] {
            let p = page(&lines);
            assert_eq!(found(&p, query), [lines.concat()]);
            assert_eq!(found(&p, &query.replace('-', "")).len(), 0);
        }
    }

    #[test]
    fn a_dash_between_words_does_not_join_lines() {
        let p = page(&["Seite \u{2013}", "5 und mehr \u{2013}", "oder auch"]);
        assert_eq!(found(&p, "Seite - 5").len(), 1);
        assert_eq!(found(&p, "mehr \u{2013} oder").len(), 1);
        assert_eq!(found(&p, "mehr oder").len(), 0);
    }

    #[test]
    fn a_match_can_start_with_the_hyphen_at_a_line_end() {
        let p = page(&["Bindestrich-", "Wort"]);
        assert_eq!(found(&p, "-wort"), ["-Wort"]);
        assert_eq!(found(&p, "wort"), ["Wort"]);
    }

    #[test]
    fn characters_without_width_do_not_matter() {
        for text in ["foo\u{200B}bar", "foo\u{200C}bar"] {
            assert_eq!(found(&page(&[text]), "foobar"), [text]);
        }
        let p = page(&["foobar"]);
        for query in ["foo\u{AD}bar", "foo\u{200B}bar", "\u{FEFF}foobar"] {
            assert_eq!(found(&p, query), ["foobar"], "{query:?}");
        }
        assert_eq!(found(&page(&["a \u{200B} b"]), "a b").len(), 1);
        assert_eq!(SearchQuery::new("\u{200B}\u{AD}"), None);
    }

    #[test]
    fn ligatures_in_the_query_match_their_letters() {
        assert_eq!(found(&page(&["office"]), "o\u{FB03}ce"), ["office"]);
    }

    #[test]
    fn both_forms_of_sigma_are_one_letter() {
        assert_eq!(found(&page(&["οδός"]), "ΟΔΌΣ"), ["οδός"]);
        assert_eq!(found(&page(&["ΟΔΌΣ"]), "οδός"), ["ΟΔΌΣ"]);
    }

    #[test]
    fn matches_do_not_overlap() {
        let p = page(&["aaaa"]);
        assert_eq!(found(&p, "aa").len(), 2);
    }
}
