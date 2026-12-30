//! References to objects that a file does not have.
//!
//! The standard allows them, and they count as `null`. If a new object got such a number, whatever
//! refers to it would suddenly find that object: a page could show a note of another one.

use std::collections::HashSet;

use hayro_syntax::Pdf;
use hayro_syntax::object::{Dict, MaybeRef, Object};

/// Returns the numbers above `highest` that `trailer` and the objects of the file refer to.
pub fn above(highest: u32, pdf: &Pdf, trailer: &Dict<'_>) -> HashSet<u32> {
    let mut missing = Missing {
        highest,
        numbers: HashSet::new(),
    };
    missing.add_entries(trailer);
    for object in pdf.objects() {
        missing.add_all_in(&object);
    }
    missing.numbers
}

struct Missing {
    highest: u32,
    numbers: HashSet<u32>,
}

impl Missing {
    fn add_all_in(&mut self, object: &Object<'_>) {
        match object {
            Object::Dict(dict) => self.add_entries(dict),
            Object::Stream(stream) => self.add_entries(stream.dict()),
            Object::Array(array) => array.raw_iter().for_each(|item| self.add(&item)),
            _ => {}
        }
    }

    fn add_entries(&mut self, dict: &Dict<'_>) {
        dict.entries().for_each(|(_, value)| self.add(&value));
    }

    fn add(&mut self, value: &MaybeRef<Object<'_>>) {
        match value {
            MaybeRef::Ref(id) if id.obj_number > self.highest => {
                self.numbers.insert(id.obj_number);
            }
            MaybeRef::Ref(_) => {}
            MaybeRef::NotRef(object) => self.add_all_in(object),
        }
    }
}
