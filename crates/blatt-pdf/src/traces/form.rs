//! The form without the fields of deleted pages.
//!
//! The fields hang in a tree of their own, with their names, explanations and values. A field can
//! be on several pages, and then it goes only with the last of them.

use std::collections::HashSet;

use hayro_syntax::object::dict::keys::{
    ACRO_FORM, ANNOTS, CO, FIELDS, KIDS, PARENT, SUBTYPE, WIDGET, XFA,
};
use hayro_syntax::object::{Array, MaybeRef, Name, Object, ObjectIdentifier};

use super::{Entries, Found, MAX_DEPTH, Search};
use crate::value::Value;

/// What becomes of a field.
enum Fate<'a> {
    Stays,
    Changes(Value<'a>),
    Goes,
}

impl<'a> Search<'a, '_> {
    pub fn check_form(&mut self) {
        let Some(form) = self.entry(&self.catalog, ACRO_FORM) else {
            return;
        };
        let mut seen = HashSet::new();
        let mut entries = Entries::new();
        let fields = form.dict.get::<Array<'_>>(FIELDS);
        let fields: Vec<_> = fields.iter().flat_map(Array::raw_iter).collect();
        let had_any = !fields.is_empty();
        if let Some(left) = self.fields(fields, 0, &mut seen) {
            if left.is_empty() && had_any {
                self.traces.catalog.insert(ACRO_FORM, None);
                return self.check_loose_fields(&mut seen);
            }
            entries.insert(FIELDS, Some(Value::Array(left)));
        }
        self.check_loose_fields(&mut seen);
        // It describes the whole form once more, with all text on its pages. Programs that
        // understand it would show that instead of the fields.
        if form.dict.contains_key(XFA) {
            entries.insert(XFA, None);
        }
        // The order in which fields are calculated.
        if let Some(order) = form.dict.get::<Array<'_>>(CO) {
            let left = order.raw_iter().filter(|field| {
                let id = field.as_obj_ref().map(ObjectIdentifier::from);
                !id.is_some_and(|id| self.traces.gone.contains(&id))
            });
            entries.insert(CO, Some(Value::Array(left.map(Value::Old).collect())));
        }
        if !entries.is_empty() {
            let form = self.replace(&form, entries);
            self.traces.catalog.insert(ACRO_FORM, Some(form));
        }
    }

    /// Returns the fields that are left of these, or `None` if none of them changes.
    fn fields(
        &mut self,
        fields: Vec<MaybeRef<Object<'a>>>,
        depth: usize,
        seen: &mut HashSet<ObjectIdentifier>,
    ) -> Option<Vec<Value<'a>>> {
        let mut has_changed = false;
        let mut left = Vec::with_capacity(fields.len());
        for field in fields {
            let fate = match self.found(&field) {
                Some(found) => self.field(&found, depth, seen),
                None => Fate::Goes,
            };
            has_changed |= !matches!(fate, Fate::Stays);
            match fate {
                Fate::Stays => left.push(Value::Old(field)),
                Fate::Changes(value) => left.push(value),
                Fate::Goes => {}
            }
        }
        has_changed.then_some(left)
    }

    fn field(
        &mut self,
        field: &Found<'a>,
        depth: usize,
        seen: &mut HashSet<ObjectIdentifier>,
    ) -> Fate<'a> {
        if field.id.is_some_and(|id| !seen.insert(id)) {
            return Fate::Stays;
        }
        let kids = field.dict.get::<Array<'_>>(KIDS);
        let kids: Vec<_> = kids.iter().flat_map(Array::raw_iter).collect();
        let is_gone = if kids.is_empty() {
            self.is_on_deleted_page(field)
        } else if depth == MAX_DEPTH {
            true
        } else {
            match self.fields(kids, depth + 1, seen) {
                None => return Fate::Stays,
                Some(left) if !left.is_empty() => {
                    let entries = Entries::from([(KIDS, Some(Value::Array(left)))]);
                    return Fate::Changes(self.replace(field, entries));
                }
                Some(_) => true,
            }
        };
        if is_gone {
            self.traces.gone.extend(field.id);
            return Fate::Goes;
        }
        Fate::Stays
    }

    /// Checks the fields that are missing in the form, though a page that is left has a part of
    /// them. From there, the others would get into the file.
    fn check_loose_fields(&mut self, seen: &mut HashSet<ObjectIdentifier>) {
        for page in self.kept_pages() {
            let annotations = self.pdf.pages()[page].raw().get::<Array<'_>>(ANNOTS);
            for annotation in annotations.iter().flat_map(Array::raw_iter) {
                let Some(mut field) = self
                    .found(&annotation)
                    .filter(|found| found.dict.get::<Name<'_>>(SUBTYPE).as_deref() == Some(WIDGET))
                else {
                    continue;
                };
                for _ in 0..MAX_DEPTH {
                    let Some(parent) = self.entry(&field.dict, PARENT) else {
                        break;
                    };
                    field = parent;
                }
                if field.id.is_some_and(|id| !seen.contains(&id)) {
                    self.field(&field, 0, seen);
                }
            }
        }
    }
}
