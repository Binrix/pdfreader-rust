//! What the pages are called.
//!
//! A file does not name each page. It lists where a new way of counting begins, which no longer
//! fits once pages have other places. Every page keeps its label, because that is what is printed
//! on it. Only if the labels do nothing but count the pages, they count them anew.

use hayro_syntax::object::dict::keys::{NUMS, P, S, ST};
use hayro_syntax::object::{Dict, Name, Object, String};

use super::Search;
use crate::value::Value;

/// The label of a page: how its number is written, what is in front of it, and the number.
#[derive(Debug, Clone, PartialEq)]
struct Label {
    style: Option<Vec<u8>>,
    prefix: Vec<u8>,
    number: i64,
}

impl Label {
    fn plain(number: i64) -> Self {
        Self {
            style: Some(b"D".to_vec()),
            prefix: Vec::new(),
            number,
        }
    }

    /// Returns whether a page with this label can follow one with the label `before` without a
    /// new beginning.
    fn follows(&self, before: &Self) -> bool {
        let is_counted = self.style.is_none() || self.number == before.number.saturating_add(1);
        (&self.style, &self.prefix) == (&before.style, &before.prefix) && is_counted
    }

    fn write<'a>(self) -> Value<'a> {
        let mut entries = Vec::new();
        if let Some(style) = self.style {
            entries.push((S.to_vec(), Value::Name(style)));
        }
        if !self.prefix.is_empty() {
            entries.push((P.to_vec(), Value::String(self.prefix)));
        }
        if self.number != 1 {
            entries.push((ST.to_vec(), Value::Integer(self.number)));
        }
        Value::Dict(entries)
    }
}

/// Returns the tree of labels for the pages `sources` in this order, or `None` if the file needs
/// none.
pub fn arranged<'a>(
    search: &Search<'a, '_>,
    tree: &Dict<'a>,
    sources: &[usize],
) -> Option<Value<'a>> {
    let mut ranges = Vec::new();
    for [start, value] in search.leaves(tree, NUMS) {
        let (start, value) = (search.resolve(&start), search.resolve(&value));
        if let (Some(Object::Number(start)), Some(Object::Dict(dict))) = (start, value)
            && let Ok(start) = usize::try_from(start.as_i64())
        {
            let prefix = dict.get::<String<'_>>(P);
            let label = Label {
                style: dict.get::<Name<'_>>(S).map(|style| style.as_ref().to_vec()),
                prefix: prefix.map_or_else(Vec::new, |prefix| prefix.as_bytes().to_vec()),
                number: dict.get::<i64>(ST).unwrap_or(1),
            };
            ranges.push((start, label));
        }
    }
    ranges.sort_by_key(|(start, _)| *start);
    let label = |page: usize| match ranges.partition_point(|(start, _)| *start <= page) {
        // The first one should begin with the first page. Without it, pages are counted.
        0 => Label::plain(page as i64 + 1),
        next => {
            let (start, label) = &ranges[next - 1];
            Label {
                number: label.number.saturating_add((page - start) as i64),
                ..label.clone()
            }
        }
    };
    let count = search.is_kept.len();
    if (0..count).all(|page| label(page) == Label::plain(page as i64 + 1)) {
        return None;
    }
    let labels: Vec<Label> = sources.iter().map(|&source| label(source)).collect();
    let mut nums = Vec::new();
    for (page, label) in labels.iter().enumerate() {
        let before = page.checked_sub(1).map(|before| &labels[before]);
        if !before.is_some_and(|before| label.follows(before)) {
            nums.extend([Value::Integer(page as i64), label.clone().write()]);
        }
    }
    Some(Value::Dict(vec![(NUMS.to_vec(), Value::Array(nums))]))
}
