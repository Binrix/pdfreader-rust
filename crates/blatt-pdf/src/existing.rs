//! The annotations that the opened file already has.
//!
//! A page has a list of them. What belongs together is only tied by references: the window for the
//! comment of an annotation, the answers to it, and others that programs treat as one with it.

use std::collections::{BTreeSet, HashMap};

use blatt_crypt::decode_text;
use hayro_syntax::Pdf;
use hayro_syntax::object::dict::keys::{
    ANNOTS, AP, C, CA, CONTENTS, F, IRT, N, POPUP, QUADPOINTS, RC, RECT, SUBTYPE,
};
use hayro_syntax::object::{
    Array, Dict, MaybeRef, Name, Object, ObjectIdentifier, Rect, String as PdfString,
};
use hayro_syntax::page::Page;

use crate::EditError;
use crate::annotation::{Corners, Drawing, from_page};
use crate::changes::{self, Annotation, Markup, MarkupKind, Quad, Revised};

/// Flags of annotations that nobody gets to see: `Hidden` and `NoView`.
const NOT_SHOWN: u32 = 1 << 1 | 1 << 5;
/// Flags of those that the user must not change: `ReadOnly` and `Locked`.
const FIXED: u32 = 1 << 6 | 1 << 7;
/// Most areas that are read of a marking, which can be a whole page of text.
const MAX_AREAS: usize = 10_000;
/// Longest comment in bytes that is read. Whoever wants to know what they delete sees enough.
const MAX_COMMENT: usize = 10_000;

/// An annotation that the opened file has, and that can be revised.
#[derive(Debug, Clone, PartialEq)]
pub struct Existing {
    /// Its place in the list of its page, by which [`Page::revised`](crate::Page::revised) names
    /// it.
    pub index: usize,
    pub annotation: Annotation,
    /// How much of what is below it covers, from 0 to 1.
    pub opacity: f32,
    /// Whether it has a picture of its own. Without one, hayro does not draw it.
    pub is_drawn: bool,
    /// Whether the file asks not to change it.
    pub is_locked: bool,
    /// What people have written about it: its comment, and the answers to it.
    pub comments: Vec<String>,
    /// The places of all annotations that go along with it, in ascending order and with its own:
    /// answers, windows for comments, and those that it is one with.
    pub group: Vec<usize>,
}

const NAMES: [(MarkupKind, &[u8]); 4] = [
    (MarkupKind::Highlight, b"Highlight"),
    (MarkupKind::Underline, b"Underline"),
    (MarkupKind::StrikeOut, b"StrikeOut"),
    (MarkupKind::Squiggly, b"Squiggly"),
];

/// Returns what a PDF calls this kind of annotation.
pub fn name_of(kind: MarkupKind) -> &'static [u8] {
    let name = NAMES.iter().find(|(other, _)| *other == kind);
    name.map_or(b"", |(_, name)| name)
}

/// An entry in the list of a page.
pub struct Item<'a> {
    pub value: MaybeRef<Object<'a>>,
    /// The number of the annotation if it is an object of its own.
    pub id: Option<ObjectIdentifier>,
    pub dict: Option<Dict<'a>>,
}

/// The annotations of a page in the order in which they are drawn.
pub struct List<'a>(pub Vec<Item<'a>>);

impl<'a> List<'a> {
    /// Reads the list of `page`.
    pub fn of(pdf: &'a Pdf, page: &Page<'a>) -> Self {
        let list = page.raw().get::<Array<'_>>(ANNOTS);
        let items = list.iter().flat_map(Array::raw_iter);
        let items = items.map(|value| {
            let id = value.as_obj_ref().map(ObjectIdentifier::from);
            let dict = match (&value, id) {
                (MaybeRef::NotRef(Object::Dict(dict)), _) => Some(dict.clone()),
                // In damaged files it can also be a stream.
                (_, Some(id)) => match pdf.xref().get::<Object<'_>>(id) {
                    Some(Object::Dict(dict)) => Some(dict),
                    _ => None,
                },
                _ => None,
            };
            Item {
                id: id.filter(|_| dict.is_some()),
                value,
                dict,
            }
        });
        Self(items.collect())
    }

    /// Returns the annotations that can be revised.
    pub fn existing(&self, page: &Page<'a>) -> Vec<Existing> {
        let ties = Ties::of(self);
        let items = self.0.iter().enumerate();
        let items = items.filter_map(|(index, item)| {
            let dict = item.dict.as_ref()?;
            let flags = dict.get::<u32>(F).unwrap_or(0);
            if flags & NOT_SHOWN != 0 {
                return None;
            }
            let markup = markup(dict, page)?;
            let group = ties.group(index);
            Some(Existing {
                index,
                annotation: Annotation::Markup(markup),
                opacity: opacity(dict) as f32,
                is_drawn: is_drawn(dict),
                is_locked: flags & FIXED != 0,
                comments: self.comments(&group),
                group: group.into_iter().collect(),
            })
        });
        items.collect()
    }

    /// Returns the places of all annotations that `change` deletes, with those that go along.
    pub fn deleted(&self, change: &changes::Page) -> BTreeSet<usize> {
        let revised = change.revised.iter();
        let deleted = revised.filter(|(_, revised)| **revised == Revised::Deleted);
        let mut deleted = deleted.map(|(index, _)| *index).peekable();
        if deleted.peek().is_none() {
            return BTreeSet::new();
        }
        let ties = Ties::of(self);
        let group = |index| ties.group(index);
        let all: BTreeSet<usize> = deleted.flat_map(group).collect();
        all.into_iter()
            .filter(|index| *index < self.0.len())
            .collect()
    }

    /// Returns the annotations of `page` that `change` gives another color, by their places, and
    /// how they are drawn then. Those that it deletes are left out.
    ///
    /// # Errors
    ///
    /// Returns [`EditError::InvalidChanges`] if `change` does not fit the page.
    pub fn recolored(
        &self,
        change: &changes::Page,
        page: &Page<'_>,
    ) -> Result<Vec<(usize, Drawing)>, EditError> {
        let deleted = self.deleted(change);
        let mut recolored = Vec::new();
        for (&index, revised) in &change.revised {
            let item = self.0.get(index);
            let item = item.ok_or(EditError::InvalidChanges(
                "an annotation that does not exist",
            ))?;
            let &Revised::Recolored(color) = revised else {
                continue;
            };
            let dict = item.dict.as_ref();
            let markup = dict.and_then(|dict| Some((dict, markup(dict, page)?)));
            let (dict, markup) = markup.ok_or(EditError::InvalidChanges(
                "another color for something that is no marking",
            ))?;
            if !deleted.contains(&index) {
                let annotation = Annotation::Markup(Markup { color, ..markup });
                recolored.push((index, Drawing::new(&annotation, opacity(dict), page)?));
            }
        }
        Ok(recolored)
    }

    fn comments(&self, group: &BTreeSet<usize>) -> Vec<String> {
        let mut comments = Vec::new();
        for index in group {
            let comment = self.0[*index].dict.as_ref().and_then(comment);
            // A window can repeat what the annotation says.
            comments.extend(comment.filter(|comment| !comments.contains(comment)));
        }
        comments
    }
}

/// What ties the annotations of a page together, by their places in its list.
struct Ties {
    /// The one that each is treated as one with, if any.
    leaders: HashMap<usize, usize>,
    /// Those that go with each of them.
    followers: HashMap<usize, Vec<usize>>,
}

impl Ties {
    fn of(list: &List<'_>) -> Self {
        let ids = list.0.iter().zip(0..);
        let places: HashMap<_, usize> = ids.filter_map(|(item, i)| Some((item.id?, i))).collect();
        let mut ties = Self {
            leaders: HashMap::new(),
            followers: HashMap::new(),
        };
        for (item, i) in list.0.iter().zip(0..) {
            let Some(dict) = &item.dict else { continue };
            let place = |key: &[u8]| places.get(&dict.get_ref(key)?.into()).copied();
            let mut follow = |leader: usize, follower: usize| {
                ties.followers.entry(leader).or_default().push(follower);
            };
            if let Some(leader) = place(IRT) {
                follow(leader, i);
                if dict.get::<Name<'_>>(b"RT").as_deref() == Some(b"Group") {
                    ties.leaders.insert(i, leader);
                }
            }
            if let Some(window) = place(POPUP) {
                follow(i, window);
            }
            let is_window = dict.get::<Name<'_>>(SUBTYPE).as_deref() == Some(b"Popup");
            if let Some(parent) = place(b"Parent").filter(|_| is_window) {
                follow(parent, i);
            }
        }
        ties
    }

    /// Returns all that go along with the annotation at `index`, and that one.
    fn group(&self, index: usize) -> BTreeSet<usize> {
        let mut group = BTreeSet::new();
        let mut open = vec![index];
        while let Some(index) = open.pop() {
            if group.insert(index) {
                open.extend(self.leaders.get(&index));
                open.extend(self.followers.get(&index).into_iter().flatten());
            }
        }
        group
    }
}

/// Reads a marking of text, or returns `None` if it is another annotation or nowhere.
pub fn markup(dict: &Dict<'_>, page: &Page<'_>) -> Option<Markup> {
    let name = dict.get::<Name<'_>>(SUBTYPE)?;
    let (kind, _) = NAMES.iter().find(|(_, other)| *other == name.as_ref())?;
    let points = dict.get::<Array<'_>>(QUADPOINTS);
    let points = points.iter().flat_map(Array::iter::<f32>).map(f64::from);
    let points: Vec<f64> = points.take(8 * MAX_AREAS).collect();
    let areas = points.as_chunks::<8>().0.iter();
    let areas = areas.map(|&[x0, y0, x1, y1, x2, y2, x3, y3]| {
        from_page(page, in_order([(x0, y0), (x1, y1), (x2, y2), (x3, y3)]))
    });
    let mut areas: Vec<Quad> = areas.filter(Quad::is_area).collect();
    if areas.is_empty() {
        let Rect { x0, y0, x1, y1 } = dict.get::<Rect>(RECT)?;
        areas = vec![from_page(page, [(x0, y1), (x1, y1), (x0, y0), (x1, y0)])];
        areas.retain(Quad::is_area);
    }
    (!areas.is_empty()).then(|| Markup {
        kind: *kind,
        areas: areas.into(),
        color: color(dict),
    })
}

/// Brings the corners of an area into the order of [`Quad`].
///
/// The standard goes around the area from the bottom left on, and most programs write the two
/// upper corners first and then the lower ones.
fn in_order([a, b, c, d]: Corners) -> Corners {
    let to = |from: (f64, f64), to: (f64, f64)| (to.0 - from.0, to.1 - from.1);
    let along = to(a, b);
    let goes_back = {
        let other = to(c, d);
        along.0 * other.0 + along.1 * other.1 < 0.0
    };
    let (c, d) = if goes_back { (d, c) } else { (c, d) };
    let across = to(a, c);
    // In the coordinates of the page, y points up.
    let is_above = along.0 * across.1 - along.1 * across.0 > 0.0;
    if is_above { [c, d, a, b] } else { [a, b, c, d] }
}

fn color(dict: &Dict<'_>) -> [u8; 3] {
    let shares = dict.get::<Array<'_>>(C);
    let shares: Vec<f32> = shares.iter().flat_map(Array::iter::<f32>).take(4).collect();
    let rgb = match shares[..] {
        [gray] => [gray; 3],
        [red, green, blue] => [red, green, blue],
        [cyan, magenta, yellow, black] => {
            [cyan, magenta, yellow].map(|ink| (1.0 - ink) * (1.0 - black))
        }
        _ => [0.0; 3],
    };
    rgb.map(|share| (share.clamp(0.0, 1.0) * 255.0).round() as u8)
}

/// Returns the opacity of an annotation, from 0 to 1.
pub fn opacity(dict: &Dict<'_>) -> f64 {
    let opacity = dict.get::<f32>(CA).filter(|opacity| opacity.is_finite());
    f64::from(opacity.unwrap_or(1.0).clamp(0.0, 1.0))
}

fn is_drawn(dict: &Dict<'_>) -> bool {
    let normal = |pictures: Dict<'_>| pictures.contains_key(N);
    dict.get::<Dict<'_>>(AP).is_some_and(normal)
}

/// Returns what somebody has written into an annotation.
fn comment(dict: &Dict<'_>) -> Option<String> {
    let text = |key: &[u8]| {
        let text = dict.get::<PdfString<'_>>(key)?;
        let bytes = text.as_bytes();
        let text = decode_text(&bytes[..bytes.len().min(MAX_COMMENT)]);
        Some(text.trim().to_owned()).filter(|text| !text.is_empty())
    };
    // The second one is the same with bold and colored letters, and seldom the only one.
    text(CONTENTS).or_else(|| Some(without_tags(&text(RC)?)).filter(|text| !text.is_empty()))
}

/// Returns the text of an XML document.
fn without_tags(xml: &str) -> String {
    let parts = xml.split('<').skip(1);
    let texts = parts.filter_map(|part| Some(part.split_once('>')?.1));
    texts.collect::<String>().trim().to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    const TOP_LEFT: (f64, f64) = (0.0, 10.0);
    const TOP_RIGHT: (f64, f64) = (50.0, 10.0);
    const BOTTOM_LEFT: (f64, f64) = (0.0, 0.0);
    const BOTTOM_RIGHT: (f64, f64) = (50.0, 0.0);

    #[test]
    fn corners_are_found_in_any_common_order() {
        let expected = [TOP_LEFT, TOP_RIGHT, BOTTOM_LEFT, BOTTOM_RIGHT];
        for corners in [
            expected,
            // As the standard says it.
            [BOTTOM_LEFT, BOTTOM_RIGHT, TOP_RIGHT, TOP_LEFT],
            [BOTTOM_LEFT, BOTTOM_RIGHT, TOP_LEFT, TOP_RIGHT],
            [TOP_LEFT, TOP_RIGHT, BOTTOM_RIGHT, BOTTOM_LEFT],
        ] {
            assert_eq!(in_order(corners), expected, "{corners:?}");
            // The same for text that runs upwards.
            let turn = |corners: Corners| corners.map(|(x, y)| (-y, x));
            assert_eq!(in_order(turn(corners)), turn(expected), "{corners:?}");
        }
    }

    #[test]
    fn rich_text_is_read_without_its_tags() {
        let xml = "<?xml version=\"1.0\"?><body><p>Please <b>check</b></p></body>";
        assert_eq!(without_tags(xml), "Please check");
        assert_eq!(without_tags("no tags"), "");
        assert_eq!(without_tags("<broken"), "");
    }
}
