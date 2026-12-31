//! The outline without the entries for deleted pages.
//!
//! The title of a bookmark is usually the heading on its page. So the whole entry has to go, and
//! the entries below it take its place, as they do in the sidebar of the app.

use std::collections::HashSet;

use hayro_syntax::object::ObjectIdentifier;
use hayro_syntax::object::dict::keys::{COUNT, FIRST, LAST, NEXT, OUTLINES, PARENT, PREV};
use hayro_syntax::object::{Dict, Object};

use super::{Entries, Found, MAX_DEPTH, Search};
use crate::value::Value;

struct Item<'a> {
    found: Found<'a>,
    id: ObjectIdentifier,
    is_open: bool,
    items: Vec<Item<'a>>,
}

impl Item<'_> {
    /// Returns how many entries below this one are in view while it is open.
    fn count(&self) -> i64 {
        count(&self.items)
    }
}

/// Returns how many entries these are, with those in view below them.
fn count(items: &[Item<'_>]) -> i64 {
    let below = |item: &Item<'_>| if item.is_open { item.count() } else { 0 };
    items.iter().map(|item| 1 + below(item)).sum()
}

impl<'a> Search<'a, '_> {
    pub fn check_outline(&mut self) {
        let Some(root) = self.entry(&self.catalog, OUTLINES) else {
            return;
        };
        let mut has_changed = false;
        let items = self.items(&root.dict, 0, &mut HashSet::new());
        let items = self.without_deleted(items, &mut has_changed);
        if !has_changed {
            return self.lead_items(&items);
        }
        if items.is_empty() {
            self.traces.catalog.insert(OUTLINES, None);
            return;
        }
        let mut entries = Entries::from([(COUNT, Some(Value::Integer(count(&items))))]);
        self.join(items, root.id, &mut entries);
        let root = self.replace(&root, entries);
        self.traces.catalog.insert(OUTLINES, Some(root));
    }

    fn items(
        &self,
        parent: &Dict<'a>,
        depth: usize,
        seen: &mut HashSet<ObjectIdentifier>,
    ) -> Vec<Item<'a>> {
        let mut items = Vec::new();
        let mut next = parent.get_raw::<Object<'_>>(FIRST);
        while let Some(found) = next.as_ref().and_then(|next| self.found(next)) {
            // Entries refer to each other, so each has a number.
            let Some(id) = found.id.filter(|id| depth < MAX_DEPTH && seen.insert(*id)) else {
                break;
            };
            next = found.dict.get_raw::<Object<'_>>(NEXT);
            items.push(Item {
                id,
                is_open: found.dict.get::<i64>(COUNT).is_some_and(|count| count > 0),
                items: self.items(&found.dict, depth + 1, seen),
                found,
            });
        }
        items
    }

    /// Takes out the entries that lead to deleted pages, and those that lead nowhere and have only
    /// held such entries together.
    fn without_deleted(&mut self, items: Vec<Item<'a>>, has_changed: &mut bool) -> Vec<Item<'a>> {
        let mut left = Vec::new();
        for mut item in items {
            let had_any = !item.items.is_empty();
            item.items = self.without_deleted(item.items, has_changed);
            let target = self.target_of(&item.found.dict);
            let is_empty = target.is_none() && had_any && item.items.is_empty();
            if is_empty || target.is_some_and(|page| self.is_deleted(page)) {
                *has_changed = true;
                self.traces.gone.insert(item.id);
                left.append(&mut item.items);
            } else {
                left.push(item);
            }
        }
        left
    }

    /// Corrects entries that lead to a page by its number, while all of them stay in their places.
    fn lead_items(&mut self, items: &[Item<'a>]) {
        for item in items {
            if let Some(entries) = self.led_elsewhere(&item.found.dict) {
                self.replace(&item.found, entries);
            }
            self.lead_items(&item.items);
        }
    }

    /// Makes `items` the ones below `parent`, which gets `entries` for that.
    fn join(
        &mut self,
        items: Vec<Item<'a>>,
        parent: Option<ObjectIdentifier>,
        entries: &mut Entries<'a>,
    ) {
        let ids: Vec<ObjectIdentifier> = items.iter().map(|item| item.id).collect();
        let to = |id: Option<&ObjectIdentifier>| id.map(|id| Value::Reference(*id));
        entries.insert(FIRST, to(ids.first()));
        entries.insert(LAST, to(ids.last()));
        for (i, item) in items.into_iter().enumerate() {
            let mut entries = self.led_elsewhere(&item.found.dict).unwrap_or_default();
            entries.insert(PARENT, to(parent.as_ref()));
            entries.insert(PREV, to(i.checked_sub(1).map(|before| &ids[before])));
            entries.insert(NEXT, to(ids.get(i + 1)));
            let count = item.count();
            let count = if item.is_open { count } else { -count };
            entries.insert(COUNT, (count != 0).then_some(Value::Integer(count)));
            self.join(item.items, Some(item.id), &mut entries);
            self.replace(&item.found, entries);
        }
    }
}
