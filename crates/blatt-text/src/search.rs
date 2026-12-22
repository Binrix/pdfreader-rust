//! Case-insensitive search across word and line breaks.

use std::ops::Range;

use crate::Rect;
use crate::layout::{PageText, is_cjk};

/// A prepared search string.
///
/// Matching ignores case, treats any run of whitespace in the query as one
/// word or line break, and finds words hyphenated at a line end both with and
/// without the hyphen. Dashes match hyphens, ligatures match their letters, and
/// characters without width match nothing, in the query as well as on the page.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SearchQuery {
    needle: Vec<char>,
}

impl SearchQuery {
    /// Prepares `text` for searching, or returns `None` if it is blank.
    pub fn new(text: &str) -> Option<Self> {
        let mut needle = Vec::new();
        let visible = text.chars().filter(|&c| !is_ignored(c) && c != SOFT_HYPHEN);
        for c in visible.flat_map(expand_ligature).flat_map(fold) {
            if c == ' ' {
                if needle.last().is_some_and(|&l| l != ' ') {
                    needle.push(' ');
                }
            } else {
                needle.push(c);
            }
        }
        if needle.last() == Some(&' ') {
            needle.pop();
        }
        (!needle.is_empty()).then_some(Self { needle })
    }
}

/// One occurrence of a [`SearchQuery`] on a page.
#[derive(Debug, Clone, PartialEq)]
pub struct SearchMatch {
    /// Range in [`PageText::chars`], from the first to the last matched character.
    pub chars: Range<usize>,
    /// One rectangle per line, as returned by [`PageText::rects`].
    pub rects: Vec<Rect>,
}

/// What the matcher sees of the page: folded characters and the breaks between words.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Unit {
    Char(char, usize),
    Break,
    /// A hyphen at a line end, or a soft hyphen: matches `-` or nothing.
    OptionalHyphen(usize),
}

impl PageText {
    /// Returns all non-overlapping matches of `query`, in text order.
    pub fn find(&self, query: &SearchQuery) -> Vec<SearchMatch> {
        let units = self.units();
        let mut out = Vec::new();
        let mut start = 0;
        while start < units.len() {
            let can_start = match units[start] {
                Unit::Char(..) => true,
                Unit::OptionalHyphen(_) => query.needle[0] == '-',
                Unit::Break => false,
            };
            if can_start && let Some((chars, end)) = match_at(&units, start, &query.needle) {
                out.push(SearchMatch {
                    rects: self.rects(chars.clone()),
                    chars,
                });
                start = end;
            } else {
                start += 1;
            }
        }
        out
    }

    fn units(&self) -> Vec<Unit> {
        let mut units = Vec::with_capacity(self.chars.len());
        for (l, line) in self.lines.iter().enumerate() {
            if l > 0 {
                let next = self.chars[self.words[line.words.start].chars.start].c;
                match units.last() {
                    Some(&Unit::Char('-', i))
                        if next.is_alphabetic() && !is_dash(self.chars[i].c) =>
                    {
                        units.pop();
                        units.push(Unit::OptionalHyphen(i));
                    }
                    // Numbers are never hyphenated, so this hyphen or dash belongs to the text.
                    Some(&Unit::Char('-', _)) if next.is_numeric() && ends_attached(&units) => {}
                    // Chinese and Japanese lines break between any two characters.
                    Some(&Unit::Char(_, i)) if is_cjk(self.chars[i].c) && is_cjk(next) => {}
                    _ => push_break(&mut units),
                }
            }
            for (w, word) in self.words[line.words.clone()].iter().enumerate() {
                if w > 0 {
                    push_break(&mut units);
                }
                for i in word.chars.clone() {
                    let c = self.chars[i].c;
                    // A shortcut for most of the text, which needs none of the tables.
                    if c.is_ascii() {
                        units.push(Unit::Char(c.to_ascii_lowercase(), i));
                    } else if c == SOFT_HYPHEN {
                        units.push(Unit::OptionalHyphen(i));
                    } else if !is_ignored(c) {
                        units.extend(fold(c).map(|f| Unit::Char(f, i)));
                    }
                }
            }
        }
        units
    }
}

/// Returns the matched character range and the unit index after the match.
fn match_at(units: &[Unit], start: usize, needle: &[char]) -> Option<(Range<usize>, usize)> {
    let (mut u, mut n) = (start, 0);
    let mut first = None;
    let mut last = 0;
    while n < needle.len() {
        match *units.get(u)? {
            Unit::Char(c, i) => {
                if c != needle[n] {
                    return None;
                }
                first.get_or_insert(i);
                last = i;
                n += 1;
            }
            Unit::Break => {
                if needle[n] != ' ' {
                    return None;
                }
                n += 1;
            }
            Unit::OptionalHyphen(i) => {
                if needle[n] == '-' {
                    first.get_or_insert(i);
                    last = i;
                    n += 1;
                }
            }
        }
        u += 1;
    }
    Some((first?..last + 1, u))
}

/// Ends a word, unless nothing visible has come since the last break.
fn push_break(units: &mut Vec<Unit>) {
    if units.last() != Some(&Unit::Break) {
        units.push(Unit::Break);
    }
}

/// Returns whether the last character directly follows a letter or number.
fn ends_attached(units: &[Unit]) -> bool {
    matches!(units, [.., Unit::Char(c, _), _] if c.is_alphanumeric())
}

const SOFT_HYPHEN: char = '\u{AD}';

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
