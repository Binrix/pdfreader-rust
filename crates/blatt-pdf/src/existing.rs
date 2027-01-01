//! The annotations that the opened file already has.
//!
//! A page has a list of them. What belongs together is only tied by references: the window for the
//! comment of an annotation, the answers to it, and others that programs treat as one with it.

use std::collections::{BTreeSet, HashMap, HashSet};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::Arc;

use blatt_crypt::decode_text;
use hayro_syntax::object::dict::keys::{
    ANNOTS, AP, AS, C, CA, CONTENTS, F, IRT, N, POPUP, QUADPOINTS, RC, RECT, SUBTYPE,
};
use hayro_syntax::object::{
    Array, Dict, MaybeRef, Name, Object, ObjectIdentifier, Rect, Stream, String as PdfString,
};
use hayro_syntax::page::Page;

use crate::EditError;
use crate::annotation::{Corners, Successor, from_page};
use crate::changes::{self, Annotation, Layer, Markup, MarkupKind, Note, Quad, Revised};

/// Flags of annotations that nobody gets to see: `Hidden` and `NoView`.
const NOT_SHOWN: u32 = 1 << 1 | 1 << 5;
/// Flags of those that the user must not change: `ReadOnly` and `Locked`.
const FIXED: u32 = 1 << 6 | 1 << 7;
/// The flag of those whose text the user must not change: `LockedContents`.
const FIXED_TEXT: u32 = 1 << 9;
/// Most areas that are read of a marking, which can be a whole page of text.
const MAX_AREAS: usize = 10_000;
/// Longest text that is read, in characters. It is more than anybody writes on a note, and little
/// enough for a window to show at once.
pub const MAX_TEXT: usize = 10_000;
/// Most comments of other people that are read of one annotation.
const MAX_ANSWERS: usize = 200;
/// What programs color without being told how.
const USUAL_COLOR: [u8; 3] = [255, 230, 51];

/// An annotation that the opened file has, and that can be revised.
#[derive(Debug, Clone, PartialEq)]
pub struct Existing {
    /// Its place in the list of its page, by which [`Page::revised`](crate::Page::revised) names
    /// it.
    pub index: usize,
    /// What it looks like, and its text. That has no control characters but for line breaks.
    pub annotation: Annotation,
    /// How much of what is below it covers, from 0 to 1.
    pub opacity: f32,
    /// Whether it has a picture of its own. Without one, hayro does not draw it, and
    /// [`undrawn`] tells what it is to look like.
    pub is_drawn: bool,
    /// Whether the file asks not to change it.
    pub is_locked: bool,
    /// Whether its text can be replaced. It is not so if the file asks for that, if the text
    /// belongs to another annotation, and if it is too long to be read as a whole.
    pub is_text_locked: bool,
    /// Who has written the text; empty if the file does not say.
    pub author: Arc<str>,
    /// What else people have written about it, such as answers.
    pub answers: Vec<Comment>,
    /// The places of all annotations that go along with it, in ascending order and with its own:
    /// answers, windows for comments, and those that it is one with.
    pub group: Arc<[usize]>,
}

/// What somebody has written about an annotation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Comment {
    /// Empty if the file does not say.
    pub author: Arc<str>,
    /// Without any control characters but for line breaks, and never empty.
    pub text: Arc<str>,
    /// Whether only the window of the annotation says that. It goes when the annotation is to say
    /// something else.
    pub is_in_window: bool,
}

impl Existing {
    /// Returns everything that people have written in it and about it.
    pub fn comments(&self) -> impl Iterator<Item = &str> {
        let own = Some(&**self.annotation.text()).filter(|text| !text.is_empty());
        own.into_iter().chain(self.answers.iter().map(|a| &*a.text))
    }
}

const NAMES: [(MarkupKind, &[u8]); 4] = [
    (MarkupKind::Highlight, b"Highlight"),
    (MarkupKind::Underline, b"Underline"),
    (MarkupKind::StrikeOut, b"StrikeOut"),
    (MarkupKind::Squiggly, b"Squiggly"),
];

/// Returns what a PDF calls this kind of annotation.
pub fn name_of(annotation: &Annotation) -> &'static [u8] {
    match annotation {
        Annotation::Markup(markup) => {
            let name = NAMES.iter().find(|(other, _)| *other == markup.kind);
            name.map_or(b"", |(_, name)| name)
        }
        Annotation::Note(_) => b"Text",
    }
}

/// What an annotation looks like that has no picture of its own.
#[derive(Debug, Clone, PartialEq)]
pub struct Undrawn {
    /// From bottom to top, in the coordinates of [`Quad`].
    pub layers: Vec<Layer>,
    /// How much of what is below they cover, from 0 to 1.
    pub opacity: f32,
}

/// Returns what is missing in the picture that hayro draws of a page: markings of text and notes
/// without a picture of their own, in the order in which they are to be drawn.
///
/// Nothing is missing if hayro panics on them.
pub fn undrawn(page: &Page<'_>) -> Vec<Undrawn> {
    let read = || {
        let list = List::of(page);
        let is_missing = |item: &Item<'_>| {
            let dict = item.dict.as_ref();
            dict.is_some_and(|dict| is_known(dict) && is_shown(dict) && !is_drawn(dict))
        };
        // Most pages have nothing but links, and those need no closer look.
        if !list.0.iter().any(is_missing) {
            return Vec::new();
        }
        let ties = Ties::of(&list);
        let items = list.0.iter().zip(0..);
        let missing = items.filter(|(item, index)| is_missing(item) && !ties.is_answer(*index));
        let missing = missing.filter_map(|(item, _)| {
            let dict = item.dict.as_ref()?;
            Some(Undrawn {
                layers: annotation(dict, page)?.layers(0),
                opacity: opacity(dict) as f32,
            })
        });
        missing.collect()
    };
    catch_unwind(AssertUnwindSafe(read)).unwrap_or_default()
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
    pub fn of(page: &Page<'a>) -> Self {
        let list = page.raw().get::<Array<'_>>(ANNOTS);
        let items = list.iter().flat_map(Array::raw_iter);
        let items = items.map(|value| {
            let id = value.as_obj_ref().map(ObjectIdentifier::from);
            let dict = match (&value, id) {
                (MaybeRef::NotRef(Object::Dict(dict)), _) => Some(dict.clone()),
                // In damaged files it can also be a stream.
                (_, Some(id)) => match page.xref().get::<Object<'_>>(id) {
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
        let dicts = || self.0.iter().filter_map(|item| item.dict.as_ref());
        if !dicts().any(is_known) {
            return Vec::new();
        }
        let ties = Ties::of(self);
        // All that programs treat as one have the same group, which can be very large.
        let mut groups: HashMap<usize, Arc<[usize]>> = HashMap::new();
        let items = self.0.iter().enumerate();
        let items = items.filter_map(|(index, item)| {
            let dict = item.dict.as_ref().filter(|dict| is_known(dict))?;
            if !is_shown(dict) || ties.is_answer(index) {
                return None;
            }
            let leader = ties.leader(index);
            let group = groups.entry(leader);
            let group = group.or_insert_with(|| ties.group(leader).into_iter().collect());
            let flags = dict.get::<u32>(F).unwrap_or(0);
            Some(Existing {
                index,
                annotation: annotation(dict, page)?,
                opacity: opacity(dict) as f32,
                is_drawn: is_drawn(dict),
                is_locked: flags & FIXED != 0,
                is_text_locked: flags & FIXED_TEXT != 0
                    || leader != index
                    || text(dict).is_some_and(|text| !text.is_whole),
                author: author(dict),
                answers: self.answers(index, group, &ties.windows(index)),
                group: Arc::clone(group),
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
        let mut all = BTreeSet::new();
        for index in deleted {
            // Otherwise its group is among them already.
            if !all.contains(&index) {
                all.extend(ties.group(index));
            }
        }
        all.retain(|index| *index < self.0.len());
        all
    }

    /// Returns the annotations of `page` that `change` edits, by their places, and how they are to
    /// be written. Those that it deletes are left out, and windows for comments come along.
    ///
    /// # Errors
    ///
    /// Returns [`EditError::InvalidChanges`] if `change` does not fit the page.
    pub fn edited(
        &self,
        change: &changes::Page,
        page: &Page<'_>,
    ) -> Result<Vec<(usize, Successor<'a>)>, EditError> {
        if change.revised.is_empty() {
            return Ok(Vec::new());
        }
        let deleted = self.deleted(change);
        let ties = Ties::of(self);
        let mut edited = Vec::new();
        for (&index, revised) in &change.revised {
            let item = self.0.get(index);
            let item = item.ok_or(EditError::InvalidChanges(
                "an annotation that does not exist",
            ))?;
            let Revised::Edited(edit) = revised else {
                continue;
            };
            let dict = item.dict.as_ref();
            let known = dict.and_then(|dict| Some((dict, annotation(dict, page)?)));
            let (dict, annotation) = known.ok_or(EditError::InvalidChanges(
                "an edit of something that is neither a marking nor a note",
            ))?;
            if matches!(annotation, Annotation::Markup(_)) && edit.place.is_some() {
                return Err(EditError::InvalidChanges("a marking beside its text"));
            }
            if deleted.contains(&index) {
                continue;
            }
            let windows = ties.windows(index);
            let has_own = windows.is_empty() && dict.contains_key(POPUP);
            edited.push((
                index,
                Successor::new(dict, &annotation, edit, has_own, page, change.quarter_turns)?,
            ));
            for window in windows {
                if let Some(dict) = &self.0[window].dict
                    && let Some(successor) = Successor::window(dict, &annotation, edit, page)
                {
                    edited.push((window, successor));
                }
            }
        }
        edited.sort_by_key(|(index, _)| *index);
        // Two annotations can have the same window.
        edited.dedup_by_key(|(index, _)| *index);
        Ok(edited)
    }

    /// Returns what others than the annotation at `index` say in its `group`, and its `windows` if
    /// that is something else.
    fn answers(&self, index: usize, group: &[usize], windows: &BTreeSet<usize>) -> Vec<Comment> {
        let own = self.0[index].dict.as_ref().and_then(text);
        let own = own.map(|own| own.text);
        let mut seen: HashSet<Arc<str>> = own.into_iter().collect();
        let mut answers = Vec::new();
        let others = group.iter();
        let others = others.filter(|other| **other != index && !windows.contains(other));
        // If a window says the same as an answer, it is the answer that counts.
        for other in others.chain(windows) {
            let Some(dict) = &self.0[*other].dict else {
                continue;
            };
            // Some of them only say what somebody thinks of the annotation, such as “Accepted”.
            let text = text(dict).map(|text| text.text).or_else(|| state(dict));
            // A window can repeat what the annotation says.
            if let Some(text) = text.filter(|text| seen.insert(Arc::clone(text))) {
                answers.push(Comment {
                    author: author(dict),
                    text,
                    is_in_window: windows.contains(other),
                });
                if answers.len() == MAX_ANSWERS {
                    break;
                }
            }
        }
        // That belongs to the annotation itself, so it comes before what others say.
        answers.sort_by_key(|answer| !answer.is_in_window);
        answers
    }
}

/// What ties the annotations of a page together, by their places in its list.
struct Ties {
    /// The one that each is treated as one with, if any.
    leaders: HashMap<usize, usize>,
    /// Those that go with each of them.
    followers: HashMap<usize, Vec<usize>>,
    /// Those of them that are answers, and those that are windows for comments.
    answers: HashSet<usize>,
    windows: HashSet<usize>,
}

impl Ties {
    fn of(list: &List<'_>) -> Self {
        let ids = list.0.iter().zip(0..);
        let places: HashMap<_, usize> = ids.filter_map(|(item, i)| Some((item.id?, i))).collect();
        let mut ties = Self {
            leaders: HashMap::new(),
            followers: HashMap::new(),
            answers: HashSet::new(),
            windows: HashSet::new(),
        };
        for (item, i) in list.0.iter().zip(0..) {
            let Some(dict) = &item.dict else { continue };
            let kind = dict.get::<Name<'_>>(SUBTYPE);
            let place = |key: &[u8]| places.get(&dict.get_ref(key)?.into()).copied();
            let mut follow = |leader: usize, follower: usize| {
                ties.followers.entry(leader).or_default().push(follower);
            };
            if let Some(leader) = place(IRT) {
                follow(leader, i);
                if dict.get::<Name<'_>>(b"RT").as_deref() == Some(b"Group") {
                    ties.leaders.insert(i, leader);
                } else if leader != i && kind.as_deref() == Some(b"Text") {
                    ties.answers.insert(i);
                }
            }
            if let Some(window) = place(POPUP) {
                follow(i, window);
            }
            if kind.as_deref() == Some(b"Popup") {
                ties.windows.insert(i);
                if let Some(parent) = place(b"Parent") {
                    follow(parent, i);
                }
            }
        }
        ties
    }

    /// Returns whether the annotation at `index` only answers another one, and has no sign of its
    /// own on the page.
    fn is_answer(&self, index: usize) -> bool {
        self.answers.contains(&index)
    }

    /// Returns the one that all are treated as one with that the annotation at `index` belongs to,
    /// which can be that one.
    fn leader(&self, index: usize) -> usize {
        let (mut leader, mut seen) = (index, BTreeSet::new());
        while let Some(next) = self.leaders.get(&leader) {
            if !seen.insert(leader) {
                // They go in a circle, and all in it have to come to the same one.
                let around = std::iter::successors(Some(leader), |i| self.leaders.get(i).copied());
                let around = around.skip(1).take_while(|i| *i != leader);
                return around.fold(leader, usize::min);
            }
            leader = *next;
        }
        leader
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

    /// Returns the windows for the comment of the annotation at `index`.
    fn windows(&self, index: usize) -> BTreeSet<usize> {
        let followers = self.followers.get(&index).into_iter().flatten();
        let windows = followers.filter(|other| self.windows.contains(other));
        windows.copied().collect()
    }
}

/// Returns whether this is a kind of annotation that Blatt can revise.
fn is_known(dict: &Dict<'_>) -> bool {
    dict.get::<Name<'_>>(SUBTYPE).is_some_and(|name| {
        let name = name.as_ref();
        name == b"Text" || NAMES.iter().any(|(_, other)| *other == name)
    })
}

fn is_shown(dict: &Dict<'_>) -> bool {
    dict.get::<u32>(F).unwrap_or(0) & NOT_SHOWN == 0
}

/// Reads an annotation, or returns `None` if it is of another kind or nowhere.
fn annotation(dict: &Dict<'_>, page: &Page<'_>) -> Option<Annotation> {
    let name = dict.get::<Name<'_>>(SUBTYPE)?;
    let text = text(dict).map_or_else(Arc::default, |text| text.text);
    if name.as_ref() == b"Text" {
        return Some(Annotation::Note(note(dict, text, page)?));
    }
    let (kind, _) = NAMES.iter().find(|(_, other)| *other == name.as_ref())?;
    Some(Annotation::Markup(Markup {
        kind: *kind,
        areas: areas(dict, page)?.into(),
        color: color(dict).unwrap_or(match kind {
            MarkupKind::Highlight => USUAL_COLOR,
            _ => [0; 3],
        }),
        text,
    }))
}

fn note(dict: &Dict<'_>, text: Arc<str>, page: &Page<'_>) -> Option<Note> {
    let Rect { x0, y0, x1, y1 } = dict.get::<Rect>(RECT)?;
    let (x1, y0) = match is_drawn(dict) {
        true => (x1, y0),
        // Without a picture, only the top-left corner counts. Many programs write an area there
        // that is too small to be seen, or as large as the window for the text.
        false => (x0 + f64::from(Note::SIZE), y1 - f64::from(Note::SIZE)),
    };
    let area = from_page(page, [(x0, y1), (x1, y1), (x0, y0), (x1, y0)]);
    let [left, top, right, bottom] = area.bounds();
    Some(area).filter(Quad::is_area).map(|_| Note {
        place: [left, top],
        size: [right - left, bottom - top],
        color: color(dict).unwrap_or(USUAL_COLOR),
        text,
    })
}

/// Returns where the text is that a marking is about.
fn areas(dict: &Dict<'_>, page: &Page<'_>) -> Option<Vec<Quad>> {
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
    Some(areas).filter(|areas| !areas.is_empty())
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

/// Returns the color of an annotation, or `None` if the file does not say.
fn color(dict: &Dict<'_>) -> Option<[u8; 3]> {
    let shares = dict.get::<Array<'_>>(C)?;
    let shares: Vec<f32> = shares.iter::<f32>().take(4).collect();
    let rgb = match shares[..] {
        [gray] => [gray; 3],
        [red, green, blue] => [red, green, blue],
        [cyan, magenta, yellow, black] => {
            [cyan, magenta, yellow].map(|ink| (1.0 - ink) * (1.0 - black))
        }
        _ => return None,
    };
    Some(rgb.map(|share| (share.clamp(0.0, 1.0) * 255.0).round() as u8))
}

/// Returns the opacity of an annotation, from 0 to 1.
pub fn opacity(dict: &Dict<'_>) -> f64 {
    let opacity = dict.get::<f32>(CA).filter(|opacity| opacity.is_finite());
    f64::from(opacity.unwrap_or(1.0).clamp(0.0, 1.0))
}

/// Returns whether hayro draws an annotation, by the same rules as hayro.
pub fn is_drawn(dict: &Dict<'_>) -> bool {
    let normal = dict.get::<Dict<'_>>(AP);
    let normal = normal.and_then(|pictures| pictures.get::<Object<'_>>(N));
    match normal {
        Some(Object::Stream(_)) => true,
        Some(Object::Dict(states)) => {
            let state = dict.get::<Name<'_>>(AS);
            let state = state.and_then(|state| states.get::<Stream<'_>>(state));
            state.is_some() || states.get::<Stream<'_>>(b"Off").is_some()
        }
        _ => false,
    }
}

/// What somebody has written into an annotation.
struct Text {
    /// Without any control characters but for line breaks, and never empty.
    text: Arc<str>,
    /// Whether that is all of it.
    is_whole: bool,
}

fn text(dict: &Dict<'_>) -> Option<Text> {
    let decoded = |key: &[u8]| {
        let text = dict.get::<PdfString<'_>>(key)?;
        // Four bytes for each character, and some more for what is left out.
        let bytes = text.as_bytes();
        let most = bytes.len().min(8 * MAX_TEXT);
        Some((decode_text(&bytes[..most]), most == bytes.len()))
    };
    let readable = |(text, is_whole): (String, bool)| {
        let text = clean(&text);
        let end = text.char_indices().nth(MAX_TEXT).map(|(end, _)| end);
        let is_whole = is_whole && end.is_none();
        let text = text[..end.unwrap_or(text.len())].trim();
        (!text.is_empty()).then(|| Text {
            is_whole,
            // Whoever reads it is to know that there is more.
            text: match is_whole {
                true => text.into(),
                false => format!("{text} …").into(),
            },
        })
    };
    // The second one is the same with bold and colored letters, and seldom the only one.
    let plain = decoded(CONTENTS).and_then(readable);
    plain.or_else(|| {
        let (text, is_whole) = decoded(RC)?;
        readable((without_tags(&text), is_whole))
    })
}

/// Returns who has written an annotation.
fn author(dict: &Dict<'_>) -> Arc<str> {
    /// Most characters of a name.
    const LONGEST: usize = 100;
    let name = dict.get::<PdfString<'_>>(b"T");
    let name = name.map(|name| {
        let bytes = name.as_bytes();
        let name = clean(&decode_text(&bytes[..bytes.len().min(4 * LONGEST)]));
        let words: Vec<&str> = name.split_whitespace().collect();
        words.join(" ").chars().take(LONGEST).collect::<String>()
    });
    name.unwrap_or_default().into()
}

/// Returns what an annotation says about the state of another one.
fn state(dict: &Dict<'_>) -> Option<Arc<str>> {
    let state = dict.get::<PdfString<'_>>(b"State")?;
    let bytes = state.as_bytes();
    let state = clean(&decode_text(&bytes[..bytes.len().min(100)]));
    Some(state.trim().into()).filter(|state: &Arc<str>| !state.is_empty())
}

/// Ends all lines in the same way, and leaves out what cannot be seen: control characters, and
/// those that would show text in another order than it is written.
pub fn clean(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '\r' => {
                chars.next_if_eq(&'\n');
                out.push('\n');
            }
            '\u{2028}' | '\u{2029}' => out.push('\n'),
            '\n' | '\t' => out.push(c),
            '\u{202A}'..='\u{202E}' | '\u{2066}'..='\u{2069}' | '\u{FEFF}' => {}
            _ if c.is_control() => {}
            _ => out.push(c),
        }
    }
    out
}

/// Returns the text of an XML document, with a line for each of its paragraphs.
fn without_tags(xml: &str) -> String {
    let mut out = String::new();
    for part in xml.split('<').skip(1) {
        let Some((tag, text)) = part.split_once('>') else {
            continue;
        };
        if tag.starts_with("/p") || tag.starts_with("br") {
            out.push('\n');
        }
        let mut rest = text;
        while let Some((before, after)) = rest.split_once('&') {
            out.push_str(before);
            let found = after.split_once(';').and_then(|(name, after)| {
                let c = match name {
                    "amp" => '&',
                    "lt" => '<',
                    "gt" => '>',
                    "quot" => '"',
                    "apos" => '\'',
                    _ => {
                        let number = name.strip_prefix('#')?;
                        let number = match number.strip_prefix(['x', 'X']) {
                            Some(hexadecimal) => u32::from_str_radix(hexadecimal, 16),
                            None => number.parse(),
                        };
                        char::from_u32(number.ok()?)?
                    }
                };
                Some((c, after))
            });
            let (c, after) = found.unwrap_or(('&', after));
            out.push(c);
            rest = after;
        }
        out.push_str(rest);
    }
    out.trim().to_owned()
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
        let lines = "<body><p>1 &lt; 2 &amp; 3</p>\n<p>&#8364;&#x20AC;<br/>&none; &</p></body>";
        assert_eq!(without_tags(lines), "1 < 2 & 3\n\n€€\n&none; &");
    }

    #[test]
    fn nothing_hides_in_a_text() {
        assert_eq!(clean("a\r\nb\rc\nd\u{2029}e\tf"), "a\nb\nc\nd\ne\tf");
        // Control characters, and one that would show “exe.pdf” for “fdp.exe”.
        assert_eq!(clean("\0a\u{7}\u{1b}[31m\u{9f}\u{202e}fdp"), "a[31mfdp");
        assert_eq!(clean("ü 漢字 🙂 \u{300}"), "ü 漢字 🙂 \u{300}");
    }

    #[test]
    fn whatever_goes_in_a_circle_has_one_leader() {
        let ties = Ties {
            // 4 belongs to a circle of three, and 5 to nothing.
            leaders: [(1, 2), (2, 3), (3, 1), (4, 3)].into(),
            followers: HashMap::new(),
            answers: HashSet::new(),
            windows: HashSet::new(),
        };
        assert_eq!(
            [1, 2, 3, 4, 5].map(|index| ties.leader(index)),
            [1, 1, 1, 1, 5]
        );
    }
}
