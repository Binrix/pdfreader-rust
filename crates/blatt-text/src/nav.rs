//! Outline, destinations, page labels and links.
//!
//! hayro has no API for these, so they are read from the document's objects
//! through hayro-syntax. Reading never fails as a whole: broken entries are
//! skipped, and cycles and runaway nesting are cut off.

use std::collections::{HashMap, HashSet};

use hayro_interpret::hayro_syntax::object::dict::keys::{
    A, ANNOTS, COUNT, D, DEST, DESTS, F, FIRST, KIDS, N, NAMES, NEXT, NUMS, OUTLINES, P,
    PAGE_LABELS, QUADPOINTS, RECT, S, ST, SUBTYPE, TITLE, URI,
};
use hayro_interpret::hayro_syntax::object::{
    Array, Dict, MaybeRef, Name, ObjRef, Object, ObjectIdentifier, Rect as PdfRect,
    String as PdfString,
};
use hayro_interpret::hayro_syntax::page::Page;
use hayro_interpret::hayro_syntax::xref::XRef;
use hayro_interpret::kurbo::{Affine, Point as KurboPoint};
use hayro_interpret::util::TransformExt;

use crate::{Point, Rect};

/// Deeper outlines and name trees are almost certainly broken or malicious.
const MAX_DEPTH: u32 = 64;
/// Upper bound for outline items, so a cyclic or huge outline cannot stall the viewer.
const MAX_OUTLINE_ITEMS: usize = 100_000;
/// Upper bound for the clickable areas of a page. The fullest page of the test corpus has 238.
const MAX_LINK_AREAS: usize = 10_000;
/// Longest web address in bytes that is kept whole; no program opens one that long, and many
/// links can share the same one.
const MAX_URI: usize = 4096;
/// Annotation flags that make a link neither visible nor clickable: `Hidden` and `NoView`.
const NOT_SHOWN: u32 = 1 << 1 | 1 << 5;

/// A place in the document to jump to.
#[derive(Debug, Clone, PartialEq)]
pub struct Destination {
    /// Zero-based page index.
    pub page: usize,
    /// The point that belongs in the top-left corner of the view, if the
    /// destination fixes one; with only one coordinate given, the other is
    /// the page edge.
    pub at: Option<Point>,
    pub fit: Fit,
}

/// How a [`Destination`] wants the page to be zoomed.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Fit {
    /// Keep the zoom, or switch to `zoom` (1.0 = 100 %) if given.
    Xyz { zoom: Option<f32> },
    /// Fit the whole page.
    Page,
    /// Fit the page width.
    Width,
    /// Fit the page height.
    Height,
    /// Fit this rectangle.
    Rect(Rect),
}

/// What an outline item or link leads to.
#[derive(Debug, Clone, PartialEq)]
pub enum Target {
    /// A place in this document.
    Dest(Destination),
    /// A web address or other URI, exactly as the document has it. It can be anything, so
    /// check it before use. Beyond 4 KB the rest is missing.
    Uri(String),
    /// Another page, as seen from the one with the link; only links have it.
    Step(Step),
    /// Another kind of action, by its PDF name (for example `GoToR` or `Launch`).
    Action(String),
}

/// How a link turns the pages. Where it leads depends on the order that they have by then.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Step {
    Next,
    Previous,
    First,
    Last,
}

/// An entry of the document outline (bookmarks).
#[derive(Debug, Clone, PartialEq)]
pub struct OutlineItem {
    pub title: String,
    /// `None` if the item has no target or the target cannot be resolved.
    pub target: Option<Target>,
    /// The document asks to show the children expanded.
    pub open: bool,
    pub children: Vec<OutlineItem>,
}

/// A link annotation on a page.
///
/// Among overlapping links, the one that comes later on the page is on top.
#[derive(Debug, Clone, PartialEq)]
pub struct Link {
    /// The clickable areas inside the page, at least one; a link that goes on in the next line
    /// has several.
    pub areas: Vec<Rect>,
    pub target: Target,
}

pub(crate) type NamedDests = HashMap<Vec<u8>, Destination>;

/// Reads navigation structures of one document.
pub(crate) struct Nav<'a, 'p> {
    pub xref: &'a XRef,
    pub pages: &'p [Page<'a>],
    pub page_index: &'p HashMap<ObjRef, usize>,
    /// `None` while the named destinations themselves are being collected.
    pub names: Option<&'p NamedDests>,
}

impl<'a> Nav<'a, '_> {
    pub fn catalog(&self) -> Option<Dict<'a>> {
        self.xref.get::<Dict<'_>>(self.xref.root_id())
    }

    pub fn outline(&self) -> Vec<OutlineItem> {
        let Some(outlines) = self.catalog().and_then(|c| c.get::<Dict<'_>>(OUTLINES)) else {
            return Vec::new();
        };
        let mut seen = HashSet::new();
        let mut budget = MAX_OUTLINE_ITEMS;
        self.outline_items(outlines.get(FIRST), 0, &mut seen, &mut budget)
    }

    fn outline_items(
        &self,
        first: Option<Dict<'a>>,
        depth: u32,
        seen: &mut HashSet<ObjectIdentifier>,
        budget: &mut usize,
    ) -> Vec<OutlineItem> {
        let mut items = Vec::new();
        let mut next = first;
        while let Some(item) = next {
            if *budget == 0 || item.obj_id().is_some_and(|id| !seen.insert(id)) {
                break;
            }
            *budget -= 1;
            let children = if depth < MAX_DEPTH {
                self.outline_items(item.get(FIRST), depth + 1, seen, budget)
            } else {
                Vec::new()
            };
            items.push(OutlineItem {
                title: item
                    .get::<PdfString<'_>>(TITLE)
                    .map(|t| decode_text(t.as_bytes()))
                    .unwrap_or_default(),
                target: self.target(&item),
                open: item.get::<i32>(COUNT).is_some_and(|c| c > 0),
                children,
            });
            next = item.get(NEXT);
        }
        items
    }

    /// Returns the target of an outline item or link annotation.
    fn target(&self, dict: &Dict<'a>) -> Option<Target> {
        if let Some(dest) = dict.get::<Object<'_>>(DEST) {
            return self.dest(dest).map(Target::Dest);
        }
        let action = dict.get::<Dict<'_>>(A)?;
        let kind = action.get::<Name<'_>>(S)?;
        match kind.as_ref() {
            b"GoTo" => self.dest(action.get(D)?).map(Target::Dest),
            b"URI" => action
                .get::<PdfString<'_>>(URI)
                .map(|uri| Target::Uri(decode_uri(uri.as_bytes()))),
            other => Some(Target::Action(String::from_utf8_lossy(other).into_owned())),
        }
    }

    /// Resolves an explicit destination array or the name of one.
    fn dest(&self, dest: Object<'a>) -> Option<Destination> {
        match dest {
            Object::Array(array) => self.explicit_dest(&array),
            Object::Name(name) => self.names?.get(name.as_ref()).cloned(),
            Object::String(name) => self.names?.get(name.as_bytes()).cloned(),
            _ => None,
        }
    }

    /// Resolves the value of a named destination: an array, or a dictionary holding it in `/D`.
    fn dest_value(&self, value: Object<'a>) -> Option<Destination> {
        match value {
            Object::Array(array) => self.explicit_dest(&array),
            Object::Dict(dict) => self.explicit_dest(&dict.get::<Array<'_>>(D)?),
            _ => None,
        }
    }

    fn explicit_dest(&self, array: &Array<'a>) -> Option<Destination> {
        let mut items = array.raw_iter();
        let page = match items.next()? {
            MaybeRef::Ref(r) => *self.page_index.get(&r)?,
            // Meant for remote destinations, but some producers use page numbers locally too.
            MaybeRef::NotRef(Object::Number(n)) => usize::try_from(n.as_i64()).ok()?,
            MaybeRef::NotRef(_) => return None,
        };
        let page_obj = self.pages.get(page)?;
        let kind = match items.next() {
            Some(MaybeRef::NotRef(Object::Name(name))) => name.as_ref().to_vec(),
            _ => Vec::new(),
        };
        let args: Vec<Option<f64>> = items.map(|item| self.number(item)).collect();
        let arg = |i: usize| args.get(i).copied().flatten();

        let transform = page_transform(page_obj);
        let crop = page_obj.intersected_crop_box();
        let point = |left: Option<f64>, top: Option<f64>| {
            let p = transform * KurboPoint::new(left.unwrap_or(crop.x0), top.unwrap_or(crop.y1));
            Point {
                x: p.x as f32,
                y: p.y as f32,
            }
        };

        let (at, fit) = match kind.as_slice() {
            b"Fit" | b"FitB" => (None, Fit::Page),
            b"FitH" | b"FitBH" => (arg(0).map(|top| point(None, Some(top))), Fit::Width),
            b"FitV" | b"FitBV" => (arg(0).map(|left| point(Some(left), None)), Fit::Height),
            b"FitR" => {
                let rect = Rect::from_points([
                    point(Some(arg(0)?), Some(arg(1)?)),
                    point(Some(arg(2)?), Some(arg(3)?)),
                ])?;
                (
                    Some(Point {
                        x: rect.x0,
                        y: rect.y0,
                    }),
                    Fit::Rect(rect),
                )
            }
            // XYZ, and the fallback for missing or unknown kinds.
            _ => {
                let (left, top) = (arg(0), arg(1));
                let at = (left.is_some() || top.is_some()).then(|| point(left, top));
                let zoom = arg(2).filter(|z| *z > 0.0).map(|z| z as f32);
                (at, Fit::Xyz { zoom })
            }
        };
        Some(Destination { page, at, fit })
    }

    fn number(&self, item: MaybeRef<Object<'a>>) -> Option<f64> {
        let object = match item {
            MaybeRef::Ref(r) => self.xref.get::<Object<'_>>(r.into())?,
            MaybeRef::NotRef(o) => o,
        };
        match object {
            Object::Number(n) => Some(n.as_f64()),
            _ => None,
        }
    }

    /// Collects the named destinations of the `/Dests` dictionary and the `/Dests` name tree.
    pub fn named_dests(&self) -> NamedDests {
        let mut out = NamedDests::new();
        let Some(catalog) = self.catalog() else {
            return out;
        };
        if let Some(tree) = catalog
            .get::<Dict<'_>>(NAMES)
            .and_then(|n| n.get::<Dict<'_>>(DESTS))
        {
            self.name_tree(&tree, 0, &mut HashSet::new(), &mut out);
        }
        // PDF 1.1 style; the name tree wins if a name appears in both.
        if let Some(dests) = catalog.get::<Dict<'_>>(DESTS) {
            for (name, value) in dests.entries() {
                let value = match value {
                    MaybeRef::Ref(r) => self.xref.get::<Object<'_>>(r.into()),
                    MaybeRef::NotRef(o) => Some(o),
                };
                if let Some(dest) = value.and_then(|v| self.dest_value(v)) {
                    out.entry(name.as_ref().to_vec()).or_insert(dest);
                }
            }
        }
        out
    }

    fn name_tree(
        &self,
        node: &Dict<'a>,
        depth: u32,
        seen: &mut HashSet<ObjectIdentifier>,
        out: &mut NamedDests,
    ) {
        if depth > MAX_DEPTH || node.obj_id().is_some_and(|id| !seen.insert(id)) {
            return;
        }
        if let Some(names) = node.get::<Array<'_>>(NAMES) {
            let mut entries = names.iter::<Object<'_>>();
            while let (Some(key), Some(value)) = (entries.next(), entries.next()) {
                if let Object::String(key) = key
                    && let Some(dest) = self.dest_value(value)
                {
                    out.entry(key.as_bytes().to_vec()).or_insert(dest);
                }
            }
        }
        if let Some(kids) = node.get::<Array<'_>>(KIDS) {
            for kid in kids.filter_iter::<Dict<'_>>() {
                self.name_tree(&kid, depth + 1, seen, out);
            }
        }
    }

    /// Returns the label of every page, or `None` if the document defines no labels.
    pub fn page_labels(&self) -> Option<Vec<String>> {
        let tree = self.catalog()?.get::<Dict<'_>>(PAGE_LABELS)?;
        let mut ranges = Vec::new();
        self.number_tree(&tree, 0, &mut HashSet::new(), &mut ranges);
        if ranges.is_empty() {
            return None;
        }
        ranges.sort_by_key(|(start, _)| *start);
        let labels = (0..self.pages.len())
            .map(|page| {
                match ranges.partition_point(|(start, _)| *start <= page) {
                    // The first range must start at page 0; label pages before it plainly.
                    0 => (page + 1).to_string(),
                    i => {
                        let (start, style) = &ranges[i - 1];
                        style.label(page - start)
                    }
                }
            })
            .collect();
        Some(labels)
    }

    fn number_tree(
        &self,
        node: &Dict<'a>,
        depth: u32,
        seen: &mut HashSet<ObjectIdentifier>,
        out: &mut Vec<(usize, LabelStyle)>,
    ) {
        if depth > MAX_DEPTH || node.obj_id().is_some_and(|id| !seen.insert(id)) {
            return;
        }
        if let Some(nums) = node.get::<Array<'_>>(NUMS) {
            let mut entries = nums.iter::<Object<'_>>();
            while let (Some(key), Some(value)) = (entries.next(), entries.next()) {
                if let (Object::Number(start), Object::Dict(dict)) = (key, value)
                    && let Ok(start) = usize::try_from(start.as_i64())
                {
                    out.push((start, LabelStyle::read(&dict)));
                }
            }
        }
        if let Some(kids) = node.get::<Array<'_>>(KIDS) {
            for kid in kids.filter_iter::<Dict<'_>>() {
                self.number_tree(&kid, depth + 1, seen, out);
            }
        }
    }

    /// Returns the link annotations of a page; `page` must be in range.
    ///
    /// Links that cannot be clicked or lead nowhere are left out.
    pub fn links(&self, page: usize) -> Vec<Link> {
        let page_obj = &self.pages[page];
        let Some(annots) = page_obj.raw().get::<Array<'_>>(ANNOTS) else {
            return Vec::new();
        };
        let mut budget = MAX_LINK_AREAS;
        annots
            .filter_iter::<Dict<'_>>()
            .filter(|a| {
                a.get::<Name<'_>>(SUBTYPE)
                    .is_some_and(|s| s.as_ref() == b"Link")
            })
            .filter(|a| a.get::<u32>(F).unwrap_or(0) & NOT_SHOWN == 0)
            .filter_map(|annot| {
                let areas = link_areas(&annot, page_obj);
                let target = match self.target(&annot)? {
                    Target::Action(kind) if kind == "Named" => named_action(&annot)?,
                    target => target,
                };
                (!areas.is_empty()).then_some(Link { areas, target })
            })
            .take_while(|link| {
                let fits = link.areas.len() <= budget;
                budget = budget.saturating_sub(link.areas.len());
                fits
            })
            .collect()
    }
}

/// Returns what the named action of a link does, or its name if it does not turn the pages.
fn named_action(annot: &Dict<'_>) -> Option<Target> {
    let name = annot.get::<Dict<'_>>(A)?.get::<Name<'_>>(N)?;
    Some(match name.as_ref() {
        b"NextPage" => Target::Step(Step::Next),
        b"PrevPage" => Target::Step(Step::Previous),
        b"FirstPage" => Target::Step(Step::First),
        b"LastPage" => Target::Step(Step::Last),
        other => Target::Action(String::from_utf8_lossy(other).into_owned()),
    })
}

/// Returns where a link can be clicked: its quadrilaterals, or the rectangle around it if it has none.
///
/// The rectangle of a link that goes on in the next line contains text that is not part of it.
fn link_areas(annot: &Dict<'_>, page: &Page<'_>) -> Vec<Rect> {
    let transform = page_transform(page);
    let (width, height) = page.render_dimensions();
    let visible = Rect {
        x0: 0.0,
        y0: 0.0,
        x1: width,
        y1: height,
    };
    let area = |corners: [(f64, f64); 4]| {
        Rect::from_points(corners.map(|(x, y)| {
            let p = transform * KurboPoint::new(x, y);
            Point {
                x: p.x as f32,
                y: p.y as f32,
            }
        }))
    };
    let Some(whole) = annot
        .get::<PdfRect>(RECT)
        .and_then(|r| area([(r.x0, r.y0), (r.x1, r.y0), (r.x1, r.y1), (r.x0, r.y1)]))
        .and_then(|r| r.intersection(visible))
    else {
        return Vec::new();
    };
    let quads: Vec<f64> = annot
        .get::<Array<'_>>(QUADPOINTS)
        .map(|quads| {
            let numbers = quads.iter::<f32>().map(f64::from);
            numbers.take(MAX_LINK_AREAS * 8).collect()
        })
        .unwrap_or_default();
    let areas: Vec<Rect> = quads
        .as_chunks::<8>()
        .0
        .iter()
        // Producers disagree on the order of the corners, so only their extent counts.
        .filter_map(|&[x0, y0, x1, y1, x2, y2, x3, y3]| {
            area([(x0, y0), (x1, y1), (x2, y2), (x3, y3)])?.intersection(whole)
        })
        .collect();
    if areas.is_empty() { vec![whole] } else { areas }
}

/// Maps PDF user space of `page` to page space (see the crate docs).
pub(crate) fn page_transform(page: &Page<'_>) -> Affine {
    page.initial_transform(true).to_kurbo()
}

#[derive(Debug, Clone, PartialEq)]
struct LabelStyle {
    style: Option<u8>,
    prefix: String,
    start: i64,
}

impl LabelStyle {
    fn read(dict: &Dict<'_>) -> Self {
        Self {
            style: dict
                .get::<Name<'_>>(S)
                .and_then(|s| s.as_ref().first().copied()),
            prefix: dict
                .get::<PdfString<'_>>(P)
                .map(|p| decode_text(p.as_bytes()))
                .unwrap_or_default(),
            start: dict.get::<i64>(ST).unwrap_or(1),
        }
    }

    fn label(&self, offset: usize) -> String {
        let n = self
            .start
            .saturating_add(i64::try_from(offset).unwrap_or(i64::MAX));
        let number = match self.style {
            Some(b'D') => n.to_string(),
            Some(b'R') => roman(n),
            Some(b'r') => roman(n).to_lowercase(),
            Some(b'A') => letters(n),
            Some(b'a') => letters(n).to_lowercase(),
            _ => String::new(),
        };
        format!("{}{number}", self.prefix)
    }
}

fn roman(n: i64) -> String {
    const DIGITS: [(i64, &str); 13] = [
        (1000, "M"),
        (900, "CM"),
        (500, "D"),
        (400, "CD"),
        (100, "C"),
        (90, "XC"),
        (50, "L"),
        (40, "XL"),
        (10, "X"),
        (9, "IX"),
        (5, "V"),
        (4, "IV"),
        (1, "I"),
    ];
    // Roman numerals have no zero or negatives, and huge values would be absurdly long.
    if !(1..=100_000).contains(&n) {
        return n.to_string();
    }
    let mut rest = n;
    let mut out = String::new();
    for (value, digits) in DIGITS {
        while rest >= value {
            out.push_str(digits);
            rest -= value;
        }
    }
    out
}

/// A, B, …, Z, AA, BB, …, ZZ, AAA, … as the PDF specification defines it.
fn letters(n: i64) -> String {
    if !(1..=10_000).contains(&n) {
        return n.to_string();
    }
    let index = (n - 1) as usize;
    let letter = char::from(b'A' + (index % 26) as u8);
    std::iter::repeat_n(letter, index / 26 + 1).collect()
}

/// Decodes a PDF text string: UTF-16 or UTF-8 with byte order mark, else PDFDocEncoding.
pub(crate) fn decode_text(bytes: &[u8]) -> String {
    if let Some(rest) = bytes.strip_prefix(&[0xFE, 0xFF]) {
        let units = rest
            .as_chunks::<2>()
            .0
            .iter()
            .map(|&c| u16::from_be_bytes(c));
        return char::decode_utf16(units)
            .map(|c| c.unwrap_or(char::REPLACEMENT_CHARACTER))
            .collect();
    }
    if let Some(rest) = bytes.strip_prefix(&[0xEF, 0xBB, 0xBF]) {
        return String::from_utf8_lossy(rest).into_owned();
    }
    bytes.iter().map(|&b| pdf_doc_char(b)).collect()
}

/// Decodes a URI, which should be ASCII but can be anything, and cuts it at [`MAX_URI`].
fn decode_uri(bytes: &[u8]) -> String {
    let mut uri = match std::str::from_utf8(bytes) {
        Ok(uri) => uri.to_owned(),
        Err(_) => decode_text(bytes),
    };
    uri.truncate(uri.floor_char_boundary(MAX_URI));
    uri
}

/// Encodes a text in PDFDocEncoding, or returns `None` if that lacks one of the characters.
pub(crate) fn encode_pdf_doc(text: &str) -> Option<Vec<u8>> {
    let encode = |c| (0..=u8::MAX).find(|&b| pdf_doc_char(b) == c);
    text.chars().map(encode).collect()
}

fn pdf_doc_char(b: u8) -> char {
    const LOW: [char; 8] = [
        '\u{02D8}', '\u{02C7}', '\u{02C6}', '\u{02D9}', '\u{02DD}', '\u{02DB}', '\u{02DA}',
        '\u{02DC}',
    ];
    const HIGH: [char; 33] = [
        '\u{2022}', '\u{2020}', '\u{2021}', '\u{2026}', '\u{2014}', '\u{2013}', '\u{0192}',
        '\u{2044}', '\u{2039}', '\u{203A}', '\u{2212}', '\u{2030}', '\u{201E}', '\u{201C}',
        '\u{201D}', '\u{2018}', '\u{2019}', '\u{201A}', '\u{2122}', '\u{FB01}', '\u{FB02}',
        '\u{0141}', '\u{0152}', '\u{0160}', '\u{0178}', '\u{017D}', '\u{0131}', '\u{0142}',
        '\u{0153}', '\u{0161}', '\u{017E}', '\u{FFFD}', '\u{20AC}',
    ];
    match b {
        0x18..=0x1F => LOW[usize::from(b - 0x18)],
        0x80..=0xA0 => HIGH[usize::from(b - 0x80)],
        _ => char::from(b),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decodes_text_strings() {
        assert_eq!(decode_text(b"Kapitel 1"), "Kapitel 1");
        assert_eq!(decode_text(&[0xFE, 0xFF, 0x00, 0xDC, 0x00, 0x62]), "Üb");
        assert_eq!(decode_text(&[0xEF, 0xBB, 0xBF, 0xC3, 0xA4]), "ä");
        assert_eq!(decode_text(&[0x84, 0xA0, 0xE4]), "—€ä");
    }

    #[test]
    fn encodes_what_it_decodes() {
        assert_eq!(encode_pdf_doc("aü€—").unwrap(), [b'a', 0xFC, 0xA0, 0x84]);
        assert_eq!(encode_pdf_doc("Ω"), None);
        // Not the control character, which looks like the bullet in this encoding.
        assert_eq!(encode_pdf_doc("\u{80}"), None);
        for b in 0..=u8::MAX {
            let decoded = decode_text(&[b]);
            assert_eq!(encode_pdf_doc(&decoded).unwrap(), [b], "{b:#x}");
        }
    }

    #[test]
    fn decodes_uris_and_cuts_endless_ones() {
        assert_eq!(decode_uri("https://e.org/ü".as_bytes()), "https://e.org/ü");
        assert_eq!(decode_uri(b"https://e.org/\xFC"), "https://e.org/ü");
        assert_eq!(decode_uri(&[0xFE, 0xFF, 0x00, 0x68, 0x00, 0x69]), "hi");
        let long = format!("x{}", "ü".repeat(MAX_URI));
        assert_eq!(decode_uri(long.as_bytes()).len(), MAX_URI - 1);
    }

    #[test]
    fn formats_label_numbers() {
        assert_eq!(roman(1994), "MCMXCIV");
        assert_eq!(roman(0), "0");
        assert_eq!(letters(1), "A");
        assert_eq!(letters(27), "AA");
        assert_eq!(letters(53), "AAA");
        let style = LabelStyle {
            style: Some(b'r'),
            prefix: "Vorwort ".into(),
            start: 3,
        };
        assert_eq!(style.label(1), "Vorwort iv");
    }
}
