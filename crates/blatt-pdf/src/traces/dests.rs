//! Where links, bookmarks and names lead.

use std::collections::HashMap;

use hayro_syntax::object::dict::keys::{A, D, DEST, DESTS, NAMES, S};
use hayro_syntax::object::{Array, Dict, MaybeRef, Name, Object, ObjectIdentifier};

use super::{Entries, Search};
use crate::value::Value;

/// The pages that the names of a file lead to.
pub type Names = HashMap<Vec<u8>, usize>;

impl<'a> Search<'a, '_> {
    /// Returns the page of a target: an array, a dictionary around one, or a name.
    pub fn page_of(&self, target: &Object<'a>) -> Option<usize> {
        match target {
            Object::Array(array) => match array.raw_iter().next()? {
                MaybeRef::Ref(id) => self.page_index.get(&id.into()).copied(),
                // Meant for other files, but some programs number their own pages.
                MaybeRef::NotRef(Object::Number(number)) => {
                    let page = usize::try_from(number.as_i64()).ok()?;
                    (page < self.is_kept.len()).then_some(page)
                }
                MaybeRef::NotRef(_) => None,
            },
            Object::Dict(dict) => {
                let array = dict.get::<Array<'_>>(D)?;
                self.page_of(&Object::Array(array))
            }
            Object::Name(name) => self.names.get(name.as_ref()).copied(),
            Object::String(name) => self.names.get(name.as_bytes()).copied(),
            _ => None,
        }
    }

    /// Returns the page that a link or a bookmark leads to.
    pub fn target_of(&self, dict: &Dict<'a>) -> Option<usize> {
        if let Some(target) = dict.get::<Object<'_>>(DEST) {
            return self.page_of(&target);
        }
        let action = dict.get::<Dict<'_>>(A)?;
        let is_jump = action.get::<Name<'_>>(S).as_deref() == Some(b"GoTo");
        self.page_of(&action.get::<Object<'_>>(D).filter(|_| is_jump)?)
    }

    pub fn leads_to_deleted(&self, dict: &Dict<'a>) -> bool {
        self.target_of(dict)
            .is_some_and(|page| self.is_deleted(page))
    }

    /// Returns what to change about something that leads to a page and stays: an action that
    /// leads to a deleted one goes, and a page that is only given by its number, which is another
    /// one now, is given by its object.
    pub fn led_elsewhere(&self, dict: &Dict<'a>) -> Option<Entries<'a>> {
        let mut entries = Entries::new();
        if let Some(target) = dict.get::<Object<'_>>(DEST) {
            entries.insert(DEST, Some(self.numbered(&target)?));
            return Some(entries);
        }
        if self.leads_to_deleted(dict) {
            entries.insert(A, None);
            return Some(entries);
        }
        let action = dict.get::<Dict<'_>>(A)?;
        let is_jump = action.get::<Name<'_>>(S).as_deref() == Some(b"GoTo");
        let target = action.get::<Object<'_>>(D).filter(|_| is_jump)?;
        let target = Some(self.numbered(&target)?);
        let action = Value::with(&action, Entries::from([(D, target)]));
        entries.insert(A, Some(action));
        Some(entries)
    }

    /// Returns a target with the object of its page if it has only the number of that.
    fn numbered(&self, target: &Object<'a>) -> Option<Value<'a>> {
        let Object::Array(array) = target else {
            return None;
        };
        let mut items = array.raw_iter();
        let MaybeRef::NotRef(Object::Number(_)) = items.next()? else {
            return None;
        };
        let page = self
            .page_of(target)
            .filter(|page| !self.is_deleted(*page))?;
        let id = self.page_index.iter().find(|(_, index)| **index == page)?.0;
        let first = std::iter::once(Value::Reference(*id));
        Some(Value::Array(first.chain(items.map(Value::Old)).collect()))
    }

    /// Reads which page each name leads to.
    pub fn named_pages(&self) -> Names {
        let mut names = Names::new();
        let tree = self.catalog.get::<Dict<'_>>(NAMES);
        if let Some(tree) = tree.and_then(|names| names.get::<Dict<'_>>(DESTS)) {
            for [name, value] in self.leaves(&tree, NAMES) {
                if let Some(Object::String(name)) = self.resolve(&name)
                    && let Some(page) = self.resolve(&value).and_then(|value| self.page_of(&value))
                {
                    names.entry(name.as_bytes().to_vec()).or_insert(page);
                }
            }
        }
        // As in older files; the tree wins if a name is in both.
        let older = self.catalog.get::<Dict<'_>>(DESTS);
        for (name, value) in older.iter().flat_map(Dict::entries) {
            if let Some(page) = self.resolve(&value).and_then(|value| self.page_of(&value)) {
                names.entry(name.as_ref().to_vec()).or_insert(page);
            }
        }
        names
    }

    /// Takes out the names that lead to deleted pages.
    pub fn check_names(&mut self) {
        if let Some(older) = self.entry(&self.catalog, DESTS) {
            let mut left = Vec::new();
            let mut has_changed = false;
            for (name, value) in older.dict.entries() {
                let target = self.resolve(&value);
                let value = self.named(target.as_ref(), value, &mut has_changed);
                left.extend(value.map(|value| (name.as_ref().to_vec(), value)));
            }
            if has_changed {
                let value = Value::Dict(left);
                self.traces.catalog.insert(DESTS, Some(value));
                self.traces.gone.extend(older.id);
            }
        }
        let Some(all) = self.entry(&self.catalog, NAMES) else {
            return;
        };
        let mut entries = Entries::new();
        if let Some(tree) = self.entry(&all.dict, DESTS) {
            let mut left = Vec::new();
            let mut has_changed = false;
            for [name, value] in self.leaves(&tree.dict, NAMES) {
                let target = self.resolve(&value);
                if let Some(value) = self.named(target.as_ref(), value, &mut has_changed) {
                    left.extend([Value::Old(name), value]);
                }
            }
            if has_changed {
                let tree = Value::Dict(vec![(NAMES.to_vec(), Value::Array(left))]);
                entries.insert(DESTS, Some(tree));
            }
        }
        if self.has_deleted() {
            // Lists of what a web page has been turned into, page by page.
            for key in [b"IDS".as_slice(), b"URLS"] {
                if all.dict.contains_key(key) {
                    entries.insert(key, None);
                }
            }
        }
        if !entries.is_empty() {
            let names = self.replace(&all, entries);
            self.traces.catalog.insert(NAMES, Some(names));
        }
    }

    /// Returns what a name stands for from now on, or `None` if its page is deleted.
    fn named(
        &self,
        target: Option<&Object<'a>>,
        value: MaybeRef<Object<'a>>,
        has_changed: &mut bool,
    ) -> Option<Value<'a>> {
        let page = target.and_then(|target| self.page_of(target));
        if page.is_some_and(|page| self.is_deleted(page)) {
            *has_changed = true;
            return None;
        }
        let array = match target {
            Some(Object::Dict(dict)) => dict.get::<Array<'_>>(D).map(Object::Array),
            target => target.cloned(),
        };
        if let Some(array) = array.and_then(|array| self.numbered(&array)) {
            *has_changed = true;
            return Some(array);
        }
        Some(Value::Old(value))
    }

    /// Returns a tree of names without those that lead to objects that are gone, or `None` if it
    /// stays as it is.
    pub fn without_gone(&self, tree: &Dict<'a>) -> Option<Value<'a>> {
        let is_gone = |value: &MaybeRef<Object<'_>>| {
            let id = value.as_obj_ref().map(ObjectIdentifier::from);
            id.is_some_and(|id| self.traces.gone.contains(&id))
        };
        let leaves = self.leaves(tree, NAMES);
        let count = leaves.len();
        let left = leaves.into_iter().filter(|[_, value]| !is_gone(value));
        let left: Vec<Value<'_>> = left.flatten().map(Value::Old).collect();
        let has_changed = left.len() < 2 * count;
        has_changed.then(|| Value::Dict(vec![(NAMES.to_vec(), Value::Array(left))]))
    }
}
