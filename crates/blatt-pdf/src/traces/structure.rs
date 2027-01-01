//! The structure for screen readers without what belongs to deleted pages.
//!
//! It is a tree of headings, paragraphs and tables, whose leaves point to pieces of the pages. An
//! element can say in words what it stands for, for example what a picture shows. So an element
//! goes with its last piece, and one that has lost only some of them loses its words: nobody can
//! tell which of them are about the deleted page. The same goes for one with an annotation whose
//! text is another one now, since the words can repeat the old one. Those of a form field are mostly
//! its name, so they only go if they do repeat what has been in it.

use std::collections::HashSet;

use blatt_crypt::decode_text;
use hayro_syntax::object::dict::keys::{
    A, ACTUAL_TEXT, AF, ALT, E, ID_TREE, K, MCID, NUMS, OBJ, PARENT_TREE, PG, STRUCT_TREE_ROOT, T,
};
use hayro_syntax::object::{Dict, MaybeRef, Object, ObjectIdentifier, String as PdfString};

use super::{Entries, Found, MAX_DEPTH, Search};
use crate::existing::clean;
use crate::value::Value;

/// What an element says in words. The attributes can have the summary of a table.
const WORDS: [&[u8]; 7] = [ACTUAL_TEXT, ALT, E, T, A, AF, b"Phoneme"];

/// What is left of an element.
#[derive(Default)]
struct Rest<'a> {
    /// Whether some of its pieces are on pages that stay, and whether some are on deleted ones.
    has_kept: bool,
    has_lost: bool,
    /// Whether one of them is an annotation that says something else now.
    is_reworded: bool,
    /// Whether one of them is a field that has another value now, and whether an element has
    /// repeated the old one.
    is_refilled: bool,
    has_repeated: bool,
    /// How it has to change if it has lost any, or if one of these is so.
    entries: Entries<'a>,
}

/// All elements on the way through the tree, those below another one right after it.
#[derive(Default)]
struct Walk {
    order: Vec<ObjectIdentifier>,
    seen: HashSet<ObjectIdentifier>,
}

impl<'a> Search<'a, '_> {
    pub fn check_structure(&mut self) {
        let Some(root) = self.entry(&self.catalog, STRUCT_TREE_ROOT) else {
            return;
        };
        let mut walk = Walk::default();
        let mut rest = self.element(&root.dict, false, 0, &mut walk);
        let parents = root.dict.get::<Dict<'_>>(PARENT_TREE);
        let parents: Vec<_> = parents.iter().flat_map(|p| self.leaves(p, NUMS)).collect();
        for [_, value] in parents {
            self.check_parents(&value, &walk);
        }
        if rest.has_lost && !rest.has_kept {
            self.traces.catalog.insert(STRUCT_TREE_ROOT, None);
            return;
        }
        let ids = root.dict.get::<Dict<'_>>(ID_TREE);
        if let Some(ids) = ids.and_then(|tree| self.without_gone(&tree)) {
            rest.entries.insert(ID_TREE, Some(ids));
        }
        if !rest.entries.is_empty() {
            let root = self.replace(&root, rest.entries);
            self.traces.catalog.insert(STRUCT_TREE_ROOT, Some(root));
        }
    }

    /// Goes through the parts of an element. Pieces that do not tell their page are on that of the
    /// element, or on that of the one above; `is_deleted` tells about the latter.
    fn element(
        &mut self,
        element: &Dict<'a>,
        is_deleted: bool,
        depth: usize,
        walk: &mut Walk,
    ) -> Rest<'a> {
        let page = element.get_raw::<Object<'_>>(PG);
        let has_own = page.is_some();
        let is_deleted = match &page {
            Some(_) => self.is_deleted_page(page.as_ref()),
            None => is_deleted,
        };
        let parts = element.get_raw::<Object<'_>>(K);
        let parts: Vec<_> = match parts.as_ref().and_then(|parts| self.resolve(parts)) {
            Some(Object::Array(parts)) => parts.raw_iter().collect(),
            _ => parts.into_iter().collect(),
        };
        let mut rest = Rest {
            has_lost: parts.is_empty() && has_own && is_deleted,
            ..Rest::default()
        };
        let mut left = Vec::with_capacity(parts.len());
        for part in parts {
            match self.resolve(&part) {
                Some(Object::Dict(dict)) if is_piece(&dict) => {
                    let object = dict.get_raw::<Object<'_>>(OBJ);
                    let object = object.and_then(|object| object.as_obj_ref());
                    let is_gone = object.is_some_and(|id| self.traces.gone.contains(&id.into()));
                    let page = dict.get_raw::<Object<'_>>(PG);
                    let is_deleted = match &page {
                        Some(_) => self.is_deleted_page(page.as_ref()),
                        None => is_deleted,
                    };
                    if is_gone || is_deleted {
                        rest.has_lost = true;
                        continue;
                    }
                    rest.has_kept = true;
                    rest.is_reworded |= object.is_some_and(|id| self.reworded.contains(&id.into()));
                    let refilled = &self.filled.refilled;
                    rest.is_refilled |= object.is_some_and(|id| refilled.contains(&id.into()));
                    left.push(Value::Old(part));
                }
                Some(Object::Dict(dict)) => {
                    let id = part.as_obj_ref().map(ObjectIdentifier::from);
                    if id.is_some_and(|id| !walk.seen.insert(id)) {
                        continue;
                    }
                    let start = walk.order.len();
                    walk.order.extend(id);
                    let below = if depth < MAX_DEPTH {
                        self.element(&dict, is_deleted, depth + 1, walk)
                    } else {
                        Rest {
                            has_lost: true,
                            ..Rest::default()
                        }
                    };
                    rest.has_kept |= below.has_kept;
                    rest.has_lost |= below.has_lost;
                    rest.is_reworded |= below.is_reworded;
                    rest.is_refilled |= below.is_refilled;
                    rest.has_repeated |= below.has_repeated;
                    if below.has_lost && !below.has_kept {
                        self.traces.gone.extend(&walk.order[start..]);
                    } else if below.has_lost || below.is_reworded || below.has_repeated {
                        let found = Found { id, dict };
                        left.push(self.replace(&found, below.entries));
                    } else {
                        left.push(Value::Old(part));
                    }
                }
                // The number of a piece on the page.
                Some(Object::Number(_)) if is_deleted => rest.has_lost = true,
                Some(Object::Number(_)) => {
                    rest.has_kept = true;
                    left.push(Value::Old(part));
                }
                _ => {}
            }
        }
        let loses_all = rest.has_lost || rest.is_reworded;
        let repeats = |key: &[u8]| rest.is_refilled && self.repeats_value(element, key);
        rest.has_repeated |= WORDS.iter().any(|key| repeats(key));
        if loses_all || rest.has_repeated {
            let words = WORDS.into_iter().filter(|key| element.contains_key(key));
            let words = words.filter(|key| loses_all || repeats(key));
            rest.entries = words.map(|key| (key, None)).collect();
            rest.entries.insert(K, Some(Value::Array(left)));
            if has_own && is_deleted {
                rest.entries.insert(PG, None);
            }
        }
        rest
    }

    /// Returns whether an entry of an element has what has been in a field until now.
    fn repeats_value(&self, element: &Dict<'a>, key: &[u8]) -> bool {
        /// From how many letters on a value is not part of another word by chance.
        const LONG: usize = 4;
        let Some(words) = element.get::<PdfString<'_>>(key) else {
            return false;
        };
        let words = clean(&decode_text(words.as_bytes()));
        let mut values = self.filled.overwritten.iter();
        values.any(|value| match value.chars().count() {
            LONG.. => words.contains(value),
            _ => words.trim() == value.trim(),
        })
    }

    /// Checks an entry of the table that leads from the pieces of a page to their elements. It
    /// must not bring back an element that is missing in the tree.
    fn check_parents(&mut self, value: &MaybeRef<Object<'a>>, walk: &Walk) {
        let ids: Vec<ObjectIdentifier> = match self.resolve(value) {
            Some(Object::Array(parents)) => {
                let parents = parents.raw_iter();
                let ids = parents.filter_map(|parent| Some(parent.as_obj_ref()?.into()));
                ids.collect()
            }
            _ => value.as_obj_ref().map(Into::into).into_iter().collect(),
        };
        let unknown = ids.into_iter().filter(|id| !walk.seen.contains(id));
        self.traces.gone.extend(unknown);
    }
}

/// Returns whether a part of an element is no element, but a piece of a page or an annotation.
fn is_piece(dict: &Dict<'_>) -> bool {
    dict.contains_key(MCID) || dict.contains_key(OBJ)
}
