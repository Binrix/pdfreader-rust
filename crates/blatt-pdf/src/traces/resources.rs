//! Resources that only deleted pages have used.
//!
//! Some programs give all pages of a file the same lists of pictures, patterns and pieces of
//! content. As long as one of these pages is left, everything in the lists is reachable. So what
//! a deleted page has listed goes, unless something on the others really uses it.
//!
//! Most files have nothing of that kind, which their lists tell without reading a single page.

use std::collections::{HashMap, HashSet, hash_map::Entry};

use hayro_syntax::content::UntypedIter;
use hayro_syntax::object::dict::keys::{
    ANNOTS, AP, CHAR_PROCS, CONTENTS, EXT_G_STATE, FONT, G, PATTERN, PROPERTIES, RESOURCES, SMASK,
    XOBJECT,
};
use hayro_syntax::object::{Array, Dict, MaybeRef, Object, ObjectIdentifier, Stream};

use super::{Entries, Found, Search};
use crate::pages::Heritage;
use crate::value::Value;

/// The lists in which there can be text, or something that contains some.
const KINDS: [&[u8]; 4] = [XOBJECT, PATTERN, PROPERTIES, EXT_G_STATE];

/// The names that some content uses, for each of [`KINDS`].
type Uses = [HashSet<Vec<u8>>; 4];
/// The names that all content together uses of each list, by the address of that.
type Used = [HashMap<usize, HashSet<Vec<u8>>>; 4];

/// A list, and the resources that it is a part of.
struct Listed<'a> {
    kind: usize,
    list: Found<'a>,
    resources: Found<'a>,
    /// The page that has these resources, or `None` if something on a page has them.
    page: Option<usize>,
}

/// Something that draws with resources of its own, or else with those of what it is on.
struct Drawing<'a> {
    stream: Stream<'a>,
    resources: Dict<'a>,
}

impl<'a> Search<'a, '_> {
    pub fn check_resources(&mut self, heritage: &[Heritage<'a>]) {
        let resources: Vec<Option<Found<'a>>> = (0..self.is_kept.len())
            .map(|page| {
                let raw = self.pdf.pages()[page].raw();
                let own = self.entry(raw, RESOURCES);
                own.or_else(|| self.found(&heritage.get(page)?.resources()?))
            })
            .collect();

        let deleted = (0..self.is_kept.len()).filter(|page| self.is_deleted(*page));
        let deleted = self.lists(deleted, &resources);
        let addresses: HashSet<usize> = deleted.iter().map(|l| address(&l.list.dict)).collect();
        let id = |value: &MaybeRef<Object<'a>>| value.as_obj_ref().map(ObjectIdentifier::from);
        let entries = deleted.iter().flat_map(|listed| listed.list.dict.entries());
        let objects: HashSet<_> = entries.filter_map(|(_, value)| id(&value)).collect();
        let was_deleted = |list: &Dict<'a>, value: &MaybeRef<Object<'a>>| {
            let is_listed = id(value).is_some_and(|id| objects.contains(&id));
            is_listed || addresses.contains(&address(list))
        };

        let mut kept = self.lists(self.kept_pages(), &resources);
        kept.retain(|listed| {
            let list = &listed.list.dict;
            list.entries().any(|(_, value)| was_deleted(list, &value))
        });
        if kept.is_empty() {
            return;
        }
        let used = self.used(&resources);
        // Each dictionary is written once, with all of its lists that change.
        let mut parts: HashMap<(Option<usize>, usize), (Found<'a>, Entries<'a>)> = HashMap::new();
        for listed in kept {
            let list = &listed.list.dict;
            let used = used[listed.kind].get(&address(list));
            let is_unused = |name: &[u8], value: &MaybeRef<Object<'a>>| {
                !used.is_some_and(|used| used.contains(name)) && was_deleted(list, value)
            };
            let entries = list.entries();
            let left = entries.filter(|(name, value)| !is_unused(name.as_ref(), value));
            let left: Vec<_> = left
                .map(|(name, value)| (name.as_ref().to_vec(), Value::Old(value)))
                .collect();
            if left.len() == list.entries().count() {
                continue;
            }
            if let Some(id) = listed.list.id {
                self.traces.changed.insert(id, Value::Dict(left));
                continue;
            }
            let page = listed.page.filter(|_| listed.resources.id.is_none());
            let place = (page, address(&listed.resources.dict));
            let (_, entries) = match parts.entry(place) {
                Entry::Occupied(part) => part.into_mut(),
                Entry::Vacant(part) => part.insert((listed.resources, Entries::new())),
            };
            entries.insert(KINDS[listed.kind], Some(Value::Dict(left)));
        }
        for ((page, _), (resources, entries)) in parts {
            let value = self.replace(&resources, entries);
            if let Some(page) = page {
                let page = self.traces.pages.entry(page).or_default();
                page.insert(RESOURCES, Some(value));
            }
        }
    }

    /// Returns the lists of these pages, and those of everything that is in them.
    fn lists(
        &self,
        pages: impl Iterator<Item = usize>,
        resources: &[Option<Found<'a>>],
    ) -> Vec<Listed<'a>> {
        let mut out = Vec::new();
        let mut seen = HashSet::new();
        for page in pages {
            let mut open: Vec<(Option<usize>, Found<'a>)> = Vec::new();
            open.extend(resources[page].clone().map(|found| (Some(page), found)));
            let looks = self.looks_of_annotations(page).into_iter();
            open.extend(looks.filter_map(|look| self.own_resources(look.dict())));
            while let Some((page, resources)) = open.pop() {
                let is_new = seen.insert(address(&resources.dict));
                // What pages have in common is read once, but each of them has to change.
                if !is_new && (page.is_none() || resources.id.is_some()) {
                    continue;
                }
                for (kind, key) in KINDS.iter().enumerate() {
                    out.extend(self.entry(&resources.dict, key).map(|list| Listed {
                        kind,
                        list,
                        resources: resources.clone(),
                        page,
                    }));
                }
                if is_new {
                    let drawings = self.drawings(&resources.dict, None);
                    let own = drawings.iter().map(|drawing| drawing.stream.dict());
                    open.extend(own.filter_map(|dict| self.own_resources(dict)));
                    let fonts = values(resources.dict.get::<Dict<'_>>(FONT));
                    open.extend(fonts.filter_map(|font| self.own_resources(&font)));
                }
            }
        }
        out
    }

    fn own_resources(&self, dict: &Dict<'a>) -> Option<(Option<usize>, Found<'a>)> {
        Some((None, self.entry(dict, RESOURCES)?))
    }

    /// Returns everything in `resources` that can be drawn, or only what `uses` names.
    fn drawings(&self, resources: &Dict<'a>, uses: Option<&Uses>) -> Vec<Drawing<'a>> {
        let names = |kind: usize| -> Vec<Vec<u8>> {
            if let Some(uses) = uses {
                return uses[kind].iter().cloned().collect();
            }
            let list = resources.get::<Dict<'_>>(KINDS[kind]).unwrap_or_default();
            let names = list.keys();
            names.map(|name| name.as_ref().to_vec()).collect()
        };
        let mut out = Vec::new();
        for kind in [0, 1] {
            let list = resources.get::<Dict<'_>>(KINDS[kind]).unwrap_or_default();
            for name in names(kind) {
                out.extend(drawing(list.get::<Stream<'_>>(name), resources));
            }
        }
        // What shines through a mask is a drawing, too.
        let states = resources.get::<Dict<'_>>(EXT_G_STATE).unwrap_or_default();
        for name in names(3) {
            let state = states.get::<Dict<'_>>(name);
            let mask = state.and_then(|state| state.get::<Dict<'_>>(SMASK));
            out.extend(drawing(mask.and_then(|mask| mask.get(G)), resources));
        }
        // And so can be the letters of a font.
        for font in values(resources.get::<Dict<'_>>(FONT)) {
            let own = font.get::<Dict<'_>>(RESOURCES);
            let resources = own.unwrap_or_else(|| resources.clone());
            if let Some(letters) = font.get::<Dict<'_>>(CHAR_PROCS) {
                for name in letters.keys() {
                    out.extend(drawing(
                        letters.get::<Stream<'_>>(name.as_ref()),
                        &resources,
                    ));
                }
            }
        }
        out
    }

    /// Returns what draws the annotations of a page, in all of their states.
    fn looks_of_annotations(&self, page: usize) -> Vec<Stream<'a>> {
        let mut looks = Vec::new();
        let annotations = self.pdf.pages()[page].raw().get::<Array<'_>>(ANNOTS);
        for annotation in annotations.iter().flat_map(Array::filter_iter::<Dict<'_>>) {
            let Some(all) = annotation.get::<Dict<'_>>(AP) else {
                continue;
            };
            for key in all.keys() {
                match all.get::<Object<'_>>(key.as_ref()) {
                    Some(Object::Stream(look)) => looks.push(look),
                    Some(Object::Dict(states)) => {
                        let states = &states;
                        let names = states.keys();
                        looks.extend(
                            names.filter_map(|name| states.get::<Stream<'_>>(name.as_ref())),
                        );
                    }
                    _ => {}
                }
            }
        }
        looks
    }

    /// Reads what the pages that stay use of all their lists.
    fn used(&self, resources: &[Option<Found<'a>>]) -> Used {
        let mut used = Used::default();
        let mut seen = HashSet::new();
        for page in self.kept_pages() {
            let own = resources[page].as_ref().map(|found| found.dict.clone());
            let own = own.unwrap_or_default();
            let mut open = Vec::new();
            for look in self.looks_of_annotations(page) {
                open.extend(drawing(Some(look), &own));
            }
            let uses = read(&self.content(page), &own, &mut used);
            open.extend(self.drawings(&own, Some(&uses)));
            while let Some(Drawing { stream, resources }) = open.pop() {
                if !seen.insert((stream.obj_id(), address(&resources))) {
                    continue;
                }
                // Pictures have no content.
                if let Some(content) = is_content(&stream).then(|| stream.decoded().ok()).flatten()
                {
                    let uses = read(&content, &resources, &mut used);
                    open.extend(self.drawings(&resources, Some(&uses)));
                }
            }
        }
        used
    }

    /// Returns the content of a page. hayro would keep it in memory for good.
    fn content(&self, page: usize) -> Vec<u8> {
        let content = self.pdf.pages()[page].raw().get::<Object<'_>>(CONTENTS);
        let streams = match content {
            Some(Object::Stream(stream)) => vec![stream],
            Some(Object::Array(streams)) => streams.filter_iter::<Stream<'_>>().collect(),
            _ => Vec::new(),
        };
        // An instruction can begin in one of them and end in the next.
        let mut content = Vec::new();
        for data in streams.iter().filter_map(|stream| stream.decoded().ok()) {
            content.extend_from_slice(&data);
            content.push(b' ');
        }
        content
    }
}

/// Returns which names `content` uses, and adds them to those `used` of the lists in `resources`.
fn read(content: &[u8], resources: &Dict<'_>, used: &mut Used) -> Uses {
    let mut uses = Uses::default();
    let mut instructions = UntypedIter::new(content);
    while let Some(instruction) = instructions.next() {
        let kind = match instruction.operator.as_ref() {
            b"Do" => 0,
            b"scn" | b"SCN" => 1,
            b"BDC" | b"DP" => 2,
            b"gs" => 3,
            _ => continue,
        };
        // It is the last operand of all of them.
        if let Some(Object::Name(name)) = instruction.operands().last()
            && !uses[kind].contains(name.as_ref())
        {
            uses[kind].insert(name.as_ref().to_vec());
        }
    }
    for ((kind, uses), used) in KINDS.into_iter().zip(&uses).zip(used) {
        if let Some(list) = resources.get::<Dict<'_>>(kind) {
            let used = used.entry(address(&list)).or_default();
            used.extend(uses.iter().cloned());
        }
    }
    uses
}

fn drawing<'a>(stream: Option<Stream<'a>>, resources: &Dict<'a>) -> Option<Drawing<'a>> {
    let stream = stream?;
    let own = stream.dict().get::<Dict<'_>>(RESOURCES);
    Some(Drawing {
        resources: own.unwrap_or_else(|| resources.clone()),
        stream,
    })
}

/// Returns whether a stream consists of instructions, as opposed to the pixels of a picture.
fn is_content(stream: &Stream<'_>) -> bool {
    !stream.dict().contains_key(b"Width")
}

/// Returns where a dictionary is in the opened file, which tells it apart from all others.
fn address(dict: &Dict<'_>) -> usize {
    dict.data().as_ptr() as usize
}

/// Returns the dictionaries that `list` has names for.
fn values<'a>(list: Option<Dict<'a>>) -> impl Iterator<Item = Dict<'a>> {
    let list = list.unwrap_or_default();
    let names: Vec<_> = list.keys().collect();
    names
        .into_iter()
        .filter_map(move |name| list.get::<Dict<'_>>(name.as_ref()))
}
