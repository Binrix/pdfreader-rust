//! What a file says about its pages in other places than on the pages themselves.
//!
//! The content of a deleted page goes with the page. Its text can also be in the outline, in form
//! fields, in what screen readers use, or in the names of link targets, and all of these are
//! reachable without the page. [`Traces`] finds them, so that the new file goes without them, and
//! takes away what leads to such a page. It also brings the labels of the pages in line with
//! their new order.
//!
//! Nothing is changed in place: `Traces` only lists which objects are to go, and which are to be
//! written differently.

mod dests;
mod form;
mod labels;
mod outline;
mod resources;
mod structure;

use std::collections::{BTreeSet, HashMap, HashSet};

use hayro_syntax::Pdf;
use hayro_syntax::object::dict::keys::{
    ANNOTS, B, DECODE_PARMS, FILTER, LENGTH, METADATA, OPEN_ACTION, P, PAGE_LABELS, PIECE_INFO,
    SUBTYPE, THREADS,
};
use hayro_syntax::object::{Array, Dict, MaybeRef, Name, Object, ObjectIdentifier, Stream};

use crate::existing::{Item, List};
use crate::form::Filled;
use crate::pages::{self, Heritage};
use crate::value::Value;
use crate::write::Reference;
use crate::{Changes, Page, Revised};
use dests::Names;

/// How deep trees of all kinds can be nested. Deeper ones are damaged or made to do harm.
const MAX_DEPTH: usize = 128;
/// Entries of the catalog and of pages in which programs keep whatever they like, also the text of
/// all pages, or that list the pages for purposes of their own.
const OF_THE_FILE: [&[u8]; 5] = [
    PIECE_INFO,
    THREADS,
    b"SpiderInfo",
    b"DPartRoot",
    b"NeedsRendering",
];
const OF_THE_PAGE: [&[u8]; 3] = [PIECE_INFO, B, b"DPart"];

/// Entries of a dictionary that are to be different, or to go if there is no value.
pub type Entries<'a> = HashMap<&'static [u8], Option<Value<'a>>>;

/// What has to be written differently besides the pages, their order and their annotations.
#[derive(Default)]
pub struct Traces<'a> {
    /// Objects that the new file goes without.
    pub gone: HashSet<ObjectIdentifier>,
    /// Objects that are written like this.
    pub changed: HashMap<ObjectIdentifier, Value<'a>>,
    pub catalog: Entries<'a>,
    /// By the index of the page in the opened file.
    pub pages: HashMap<usize, Entries<'a>>,
}

/// A dictionary, and its number if it is an object of its own.
#[derive(Clone)]
struct Found<'a> {
    id: Option<ObjectIdentifier>,
    dict: Dict<'a>,
}

/// Goes through a file and collects its [`Traces`].
struct Search<'a, 'c> {
    pdf: &'a Pdf,
    changes: &'c Changes,
    /// The new places of annotations that are edited, by page and place in its list.
    edited: &'c HashMap<(usize, usize), Reference>,
    /// Those of them that say something else now.
    reworded: HashSet<ObjectIdentifier>,
    /// What changes about the fields.
    filled: &'c Filled<'a>,
    catalog: Dict<'a>,
    /// The index of each page that is an object of its own.
    page_index: HashMap<ObjectIdentifier, usize>,
    /// Whether a page is in the new file.
    is_kept: Vec<bool>,
    names: Names,
    traces: Traces<'a>,
}

impl<'a> Traces<'a> {
    /// Finds everything that `changes` make wrong or superfluous. The annotations `edited` are
    /// written anew, and this tells their pages where they are. `filled` is what changes about the
    /// fields.
    pub fn find(
        pdf: &'a Pdf,
        heritage: &[Heritage<'a>],
        changes: &Changes,
        edited: &HashMap<(usize, usize), Reference>,
        filled: &Filled<'a>,
    ) -> Self {
        let Some(mut search) = Search::new(pdf, changes, edited, filled) else {
            return Self::default();
        };
        let (is_reordered, has_deleted) = (search.is_reordered(), search.has_deleted());
        let has_lost_words = changes.has_lost_words() || !filled.overwritten.is_empty();
        if !is_reordered && !has_lost_words && edited.is_empty() {
            return Self::default();
        }
        if is_reordered {
            search.arrange_labels();
            search.names = search.named_pages();
        }
        search.check_annotations();
        if is_reordered {
            search.check_opening();
            search.check_names();
            search.check_outline();
        }
        if has_deleted {
            search.check_form();
        }
        if has_deleted || has_lost_words {
            search.check_structure();
        }
        if has_deleted {
            search.check_resources(heritage);
            search.check_file();
        }
        search.traces
    }

    /// Finds what is needed to show the pages in their new order, which has to be quick: only
    /// their labels.
    pub fn find_labels(pdf: &'a Pdf, changes: &Changes) -> Self {
        let (edited, filled) = (HashMap::new(), Filled::default());
        let Some(mut search) = Search::new(pdf, changes, &edited, &filled) else {
            return Self::default();
        };
        if search.is_reordered() {
            search.arrange_labels();
        }
        search.traces
    }

    /// Returns whether there is more to do than to bring the labels in line with a new order.
    pub fn goes_beyond_labels(&self) -> bool {
        let others = self.catalog.keys().any(|key| *key != PAGE_LABELS);
        others || !self.changed.is_empty() || !self.pages.is_empty()
    }
}

impl<'a, 'c> Search<'a, 'c> {
    fn new(
        pdf: &'a Pdf,
        changes: &'c Changes,
        edited: &'c HashMap<(usize, usize), Reference>,
        filled: &'c Filled<'a>,
    ) -> Option<Self> {
        let pages = pdf.pages();
        let mut is_kept = vec![false; pages.len()];
        for page in &changes.pages {
            is_kept[page.source] = true;
        }
        let ids = pages.iter().map(|page| pages::own_id(pdf, page));
        let page_index = ids.zip(0..).filter_map(|(id, page)| Some((id?, page)));
        Some(Self {
            pdf,
            changes,
            edited,
            reworded: HashSet::new(),
            filled,
            catalog: pdf.xref().get::<Dict<'_>>(pdf.xref().root_id())?,
            page_index: page_index.collect(),
            is_kept,
            names: Names::new(),
            traces: Traces::default(),
        })
    }

    fn is_reordered(&self) -> bool {
        let sources = self.changes.pages.iter().map(|page| page.source);
        !sources.eq(0..self.is_kept.len())
    }

    fn has_deleted(&self) -> bool {
        !self.is_kept.iter().all(|is_kept| *is_kept)
    }

    fn kept_pages(&self) -> impl Iterator<Item = usize> + use<'c> {
        self.changes.pages.iter().map(|page: &Page| page.source)
    }

    fn is_deleted(&self, page: usize) -> bool {
        self.is_kept.get(page) == Some(&false)
    }

    /// Returns whether `value` refers to a page that is not in the new file.
    fn is_deleted_page(&self, value: Option<&MaybeRef<Object<'a>>>) -> bool {
        let id = value.and_then(MaybeRef::as_obj_ref);
        let page = id.and_then(|id| self.page_index.get(&id.into()));
        page.is_some_and(|page| self.is_deleted(*page))
    }

    fn resolve(&self, value: &MaybeRef<Object<'a>>) -> Option<Object<'a>> {
        match value {
            MaybeRef::Ref(id) => self.pdf.xref().get::<Object<'_>>((*id).into()),
            MaybeRef::NotRef(object) => Some(object.clone()),
        }
    }

    fn found(&self, value: &MaybeRef<Object<'a>>) -> Option<Found<'a>> {
        Some(Found {
            id: value.as_obj_ref().map(Into::into),
            dict: self.resolve(value)?.into_dict()?,
        })
    }

    /// Returns the dictionary in an entry of `dict`.
    fn entry(&self, dict: &Dict<'a>, key: &[u8]) -> Option<Found<'a>> {
        self.found(&dict.get_raw::<Object<'_>>(key)?)
    }

    /// Notes how to write `found`, and returns what to write in its place: the reference to it, or
    /// all of it if it has no number.
    fn replace(&mut self, found: &Found<'a>, entries: Entries<'a>) -> Value<'a> {
        let value = Value::with(&found.dict, entries);
        let Some(id) = found.id else { return value };
        self.traces.changed.insert(id, value);
        Value::Reference(id)
    }

    /// Finds the annotations that go, alone or along with deleted pages, and those that lead to
    /// such a page.
    fn check_annotations(&mut self) {
        let list = |page: usize| List::of(&self.pdf.pages()[page]).0;
        let deleted: HashMap<usize, BTreeSet<usize>> = self
            .changes
            .pages
            .iter()
            .filter(|change| !change.revised.is_empty())
            .map(|change| {
                let page = &self.pdf.pages()[change.source];
                (change.source, List::of(page).deleted(change))
            })
            .collect();
        let is_deleted = |page: usize, index: usize| {
            let deleted = deleted.get(&page);
            self.is_deleted(page) || deleted.is_some_and(|deleted| deleted.contains(&index))
        };
        if self.has_deleted() || deleted.values().any(|deleted| !deleted.is_empty()) {
            let (mut kept, mut gone) = (HashSet::new(), HashSet::new());
            for page in 0..self.is_kept.len() {
                for (index, value) in list(page).into_iter().enumerate() {
                    let id = value.value.as_obj_ref().map(ObjectIdentifier::from);
                    match is_deleted(page, index) {
                        true => gone.extend(id),
                        false => kept.extend(id),
                    }
                }
            }
            self.traces.gone = gone.difference(&kept).copied().collect();
        }
        for change in &self.changes.pages {
            let edited = change.revised.iter();
            let edited =
                edited.filter(|(_, r)| matches!(r, Revised::Edited(e) if e.text.is_some()));
            let mut edited = edited.map(|(index, _)| *index).peekable();
            if edited.peek().is_some() {
                let list = list(change.source);
                let ids = edited.filter_map(|index| list.get(index)?.id);
                self.reworded.extend(ids);
            }
        }
        let is_reordered = self.is_reordered();
        for page in self.kept_pages() {
            let mut has_changed = false;
            let mut left = Vec::new();
            for (index, Item { value, .. }) in list(page).into_iter().enumerate() {
                if deleted.get(&page).is_some_and(|d| d.contains(&index)) {
                    has_changed = true;
                    continue;
                }
                if let Some(place) = self.edited.get(&(page, index)) {
                    left.push(Value::New(*place));
                    has_changed = true;
                    continue;
                }
                let found = self.found(&value).filter(|_| is_reordered);
                let Some(found) = found else {
                    left.push(Value::Old(value));
                    continue;
                };
                let is_link = found.dict.get::<Name<'_>>(SUBTYPE).as_deref() == Some(b"Link");
                if is_link && self.leads_to_deleted(&found.dict) {
                    self.traces.gone.extend(found.id);
                    has_changed = true;
                } else if let Some(entries) = self.led_elsewhere(&found.dict) {
                    left.push(self.replace(&found, entries));
                    has_changed = true;
                } else {
                    left.push(Value::Old(value));
                }
            }
            let entries = self.traces.pages.entry(page).or_default();
            if has_changed {
                let left = (!left.is_empty()).then_some(Value::Array(left));
                entries.insert(ANNOTS, left);
            }
            if self.is_kept.contains(&false) {
                let raw = self.pdf.pages()[page].raw();
                let unwanted = OF_THE_PAGE.into_iter().filter(|key| raw.contains_key(key));
                entries.extend(unwanted.map(|key| (key, None)));
            }
            if entries.is_empty() {
                self.traces.pages.remove(&page);
            }
        }
    }

    /// Checks where the file wants to be opened.
    fn check_opening(&mut self) {
        let Some(value) = self.catalog.get_raw::<Object<'_>>(OPEN_ACTION) else {
            return;
        };
        let Some(object) = self.resolve(&value) else {
            return;
        };
        if let Object::Dict(action) = &object
            && action.get::<Name<'_>>(b"S").as_deref() != Some(b"GoTo")
        {
            return;
        }
        let target = match &object {
            Object::Dict(action) => action.get::<Object<'_>>(b"D"),
            _ => Some(object),
        };
        let page = target.and_then(|target| self.page_of(&target));
        if page.is_some_and(|page| self.is_deleted(page)) {
            self.traces.catalog.insert(OPEN_ACTION, None);
        }
    }

    /// Brings the labels in line with the new order.
    fn arrange_labels(&mut self) {
        if let Some(tree) = self.entry(&self.catalog, PAGE_LABELS) {
            let sources = self.kept_pages().collect::<Vec<_>>();
            let labels = labels::arranged(self, &tree.dict, &sources);
            self.traces.catalog.insert(PAGE_LABELS, labels);
        }
    }

    /// Takes out what programs have left in the file for themselves, and small pictures of pages.
    fn check_file(&mut self) {
        for key in OF_THE_FILE {
            if self.catalog.contains_key(key) {
                self.traces.catalog.insert(key, None);
            }
        }
        let Some(MaybeRef::Ref(id)) = self.catalog.get_raw::<Object<'_>>(METADATA) else {
            return;
        };
        let stream = self.pdf.xref().get::<Stream<'_>>(id.into());
        let data = stream.as_ref().and_then(|stream| stream.decoded().ok());
        if let (Some(stream), Some(data)) = (stream, data.and_then(|data| without_pictures(&data)))
        {
            let except: [&'static [u8]; 3] = [FILTER, DECODE_PARMS, LENGTH];
            let entries = except.map(|key| (key, None)).into_iter().collect();
            let entries = Box::new(Value::with(stream.dict(), entries));
            let value = Value::Stream { entries, data };
            self.traces.changed.insert(id.into(), value);
        }
    }

    /// Returns the leaves of a tree of names or numbers, which are in `key` of its nodes.
    fn leaves(&self, root: &Dict<'a>, key: &[u8]) -> Vec<[MaybeRef<Object<'a>>; 2]> {
        let mut leaves = Vec::new();
        let mut seen = HashSet::new();
        let mut open = vec![(root.clone(), 0)];
        while let Some((node, depth)) = open.pop() {
            if let Some(array) = node.get::<Array<'_>>(key) {
                let mut items = array.raw_iter();
                while let (Some(name), Some(value)) = (items.next(), items.next()) {
                    leaves.push([name, value]);
                }
            }
            let kids = node.get::<Array<'_>>(b"Kids").filter(|_| depth < MAX_DEPTH);
            let kids = kids.iter().flat_map(Array::raw_iter);
            let kids = kids.filter_map(|kid| self.found(&kid));
            let new = kids.filter(|kid| kid.id.is_none_or(|id| seen.insert(id)));
            let first = open.len();
            open.extend(new.map(|kid| (kid.dict, depth + 1)));
            // The last one is taken first.
            open[first..].reverse();
        }
        leaves
    }

    /// Returns whether a dictionary that has to be on a page is on a deleted one.
    fn is_on_deleted_page(&self, found: &Found<'a>) -> bool {
        let is_gone = found.id.is_some_and(|id| self.traces.gone.contains(&id));
        is_gone || self.is_deleted_page(found.dict.get_raw::<Object<'_>>(P).as_ref())
    }
}

/// Returns XMP metadata without the small pictures of pages in them, or `None` if there are none.
fn without_pictures(data: &[u8]) -> Option<Vec<u8>> {
    let find = |from: usize, what: &[u8]| Some(from + crate::find(data.get(from..)?, what)?);
    let mut out = Vec::new();
    let mut at = 0;
    // The prefix is up to the file, and some older ones are still around.
    while let Some(name) = find(at, b":Thumbnails") {
        let start = data[at..name].iter().rposition(|&byte| byte == b'<');
        let (Some(start), Some(end)) = (start, find(name, b">")) else {
            break;
        };
        let start = at + start;
        let tag = [b"</", &data[start + 1..name], b":Thumbnails>"].concat();
        let end = if data[end - 1] == b'/' {
            end + 1
        } else {
            find(end, &tag).map_or(data.len(), |close| close + tag.len())
        };
        out.extend(&data[at..start]);
        at = end;
    }
    out.extend(&data[at..]);
    (at > 0).then_some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn metadata_lose_their_pictures_and_nothing_else() {
        let without = |text: &str| {
            let left = without_pictures(text.as_bytes())?;
            Some(String::from_utf8(left).unwrap())
        };
        assert_eq!(without("<a><b:Title>x</b:Title></a>"), None);
        let picture = "<xap:Thumbnails><rdf:Alt>/9j/4AAQ</rdf:Alt></xap:Thumbnails>";
        assert_eq!(
            without(&format!("<a>{picture}<c>d</c>{picture}</a>")).unwrap(),
            "<a><c>d</c></a>"
        );
        assert_eq!(without("<a><x:Thumbnails/></a>").unwrap(), "<a></a>");
        // It never ends, so nobody knows what belongs to it.
        assert_eq!(without("<a><x:Thumbnails>/9j/").unwrap(), "<a>");
    }
}
