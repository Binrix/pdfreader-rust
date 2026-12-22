//! Case-insensitive search across word and line breaks.

use std::ops::Range;

use crate::Rect;
use crate::layout::{PageText, is_cjk};

/// A prepared search string.
///
/// Matching ignores case, treats any run of whitespace in the query as one
/// word or line break, and finds words hyphenated at a line end both with and
/// without the hyphen.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SearchQuery {
    needle: Vec<char>,
}

impl SearchQuery {
    /// Prepares `text` for searching, or returns `None` if it is blank.
    pub fn new(text: &str) -> Option<Self> {
        let mut needle = Vec::new();
        for c in text.chars().flat_map(fold) {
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
            if matches!(units[start], Unit::Char(..))
                && let Some((chars, end)) = match_at(&units, start, &query.needle)
            {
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
                    Some(&Unit::Char('-', i)) if next.is_alphabetic() => {
                        units.pop();
                        units.push(Unit::OptionalHyphen(i));
                    }
                    // Chinese and Japanese lines break between any two characters.
                    Some(&Unit::Char(_, i)) if is_cjk(self.chars[i].c) && is_cjk(next) => {}
                    _ => units.push(Unit::Break),
                }
            }
            for (w, word) in self.words[line.words.clone()].iter().enumerate() {
                if w > 0 {
                    units.push(Unit::Break);
                }
                for i in word.chars.clone() {
                    let c = self.chars[i].c;
                    if c == '\u{AD}' {
                        units.push(Unit::OptionalHyphen(i));
                    } else {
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
                    last = i;
                    n += 1;
                }
            }
        }
        u += 1;
    }
    Some((first?..last + 1, u))
}

/// Lowercases `c` and maps typographic variants to the characters people type.
fn fold(c: char) -> impl Iterator<Item = char> {
    let c = match c {
        '\u{2018}' | '\u{2019}' | '\u{201A}' | '\u{2032}' => '\'',
        '\u{201C}' | '\u{201D}' | '\u{201E}' | '\u{2033}' => '"',
        '\u{2010}' | '\u{2011}' | '\u{2212}' => '-',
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
    fn matches_do_not_overlap() {
        let p = page(&["aaaa"]);
        assert_eq!(found(&p, "aa").len(), 2);
    }
}
