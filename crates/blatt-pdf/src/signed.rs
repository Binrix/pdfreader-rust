//! Finds out whether somebody has signed a file, and what that means for changes.

use std::collections::HashSet;

use blatt_crypt::decode_text;
use hayro_syntax::Pdf;
use hayro_syntax::object::dict::keys::{ACRO_FORM, DOCMDP, FIELDS, FT, KIDS, P, PERMS, SIG, V};
use hayro_syntax::object::{
    Array, Dict, MaybeRef, Name, Object, ObjectIdentifier, String as PdfString,
};

use crate::traces::Entries;
use crate::value::Value;

/// How deep fields can be nested. No form comes close to it.
const MAX_DEPTH: usize = 32;
/// Seals with which programs of Adobe turn on more features in their free reader, the second one
/// since 2005.
const RIGHTS: [&[u8]; 2] = [b"UR", b"UR3"];

/// What signatures say about changes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Signature {
    /// There is none, or only a field for one.
    None,
    /// Whoever checks it later can take every change for a forgery.
    Signed,
    /// The author has certified the file and lets others fill in its form.
    OpenForm,
}

fn catalog(pdf: &Pdf) -> Dict<'_> {
    let catalog = pdf.xref().get::<Dict<'_>>(pdf.xref().root_id());
    catalog.unwrap_or_default()
}

/// Returns whether the file has a signature, and what that lets others do.
pub fn signature(pdf: &Pdf) -> Signature {
    // Others in there are by programs, see `RIGHTS`.
    let permissions = catalog(pdf).get::<Dict<'_>>(PERMS);
    let certificate = permissions.as_ref().and_then(|p| p.get::<Dict<'_>>(DOCMDP));
    if let Some(certificate) = certificate {
        let changes = transforms(&certificate, DOCMDP).next();
        // 1 allows nothing, 2 to fill in forms, and 3 to comment as well.
        let level = changes.map_or(2, |changes| changes.get::<u32>(P).unwrap_or(2));
        return match level {
            2 | 3 => Signature::OpenForm,
            _ => Signature::Signed,
        };
    }
    let is_certified = permissions.is_some_and(|permissions| permissions.contains_key(DOCMDP));
    if is_certified || !signatures(pdf).is_empty() {
        Signature::Signed
    } else {
        Signature::None
    }
}

/// Returns the parameters with which a signature says what may change, for one `method` of it.
fn transforms<'a>(signature: &Dict<'a>, method: &[u8]) -> impl Iterator<Item = Dict<'a>> {
    let references = signature.get::<Array<'_>>(b"Reference");
    let references: Vec<Dict<'_>> = references.iter().flat_map(Array::filter_iter).collect();
    references.into_iter().filter_map(move |reference| {
        let name = reference.get::<Name<'_>>(b"TransformMethod")?;
        (name.as_ref() == method).then(|| reference.get(b"TransformParams").unwrap_or_default())
    })
}

/// The fields that signatures do not let anybody change any more, by their full names.
#[derive(Debug, Default)]
pub struct Locks {
    /// Each of them has a list of fields, and tells whether these are the only ones that may change.
    lists: Vec<(Vec<String>, bool)>,
}

impl Locks {
    /// Returns whether the field of this name is locked.
    pub fn contains(&self, name: &str) -> bool {
        self.lists.iter().any(|(names, are_open)| {
            // That of a group of fields stands for all of them.
            let is_in = |other: &String| {
                let rest = name.strip_prefix(other.as_str());
                rest.is_some_and(|rest| rest.is_empty() || rest.starts_with('.'))
            };
            names.iter().any(is_in) != *are_open
        })
    }
}

/// Finds the fields that signatures have locked.
pub fn locks(pdf: &Pdf) -> Locks {
    let signatures = signatures(pdf);
    let changes = signatures
        .iter()
        .flat_map(|signature| transforms(signature, b"FieldMDP"));
    let lists = changes.map(|changes| {
        let names = changes.get::<Array<'_>>(FIELDS);
        let names = names.iter().flat_map(Array::filter_iter::<PdfString<'_>>);
        let names = names.map(|name| decode_text(name.as_bytes())).collect();
        match changes.get::<Name<'_>>(b"Action").as_deref() {
            Some(b"Include") => (names, false),
            Some(b"Exclude") => (names, true),
            _ => (Vec::new(), true),
        }
    });
    Locks {
        lists: lists.collect(),
    }
}

/// Returns the entry of the catalog without the seals of Adobe, or `None` if there are none.
///
/// Every change breaks them. Its reader would then say that the file has been changed and that it
/// cannot use these features any more, each time that somebody opens it.
pub fn without_rights(pdf: &Pdf) -> Option<Option<Value<'_>>> {
    let permissions = catalog(pdf).get::<Dict<'_>>(PERMS)?;
    if !RIGHTS.iter().any(|key| permissions.contains_key(key)) {
        return None;
    }
    let others = permissions
        .keys()
        .any(|key| !RIGHTS.contains(&key.as_ref()));
    let entries: Entries<'_> = RIGHTS.into_iter().map(|key| (key, None)).collect();
    Some(others.then(|| Value::with(&permissions, entries)))
}

/// Returns all signatures in the form.
fn signatures(pdf: &Pdf) -> Vec<Dict<'_>> {
    let form = catalog(pdf).get::<Dict<'_>>(ACRO_FORM);
    let fields = form.and_then(|form| form.get::<Array<'_>>(FIELDS));
    let mut found = Vec::new();
    if let Some(fields) = fields {
        find_signatures(pdf, &fields, false, 0, &mut HashSet::new(), &mut found);
    }
    found
}

/// Looks for signatures in `fields`, which take their kind from the field above them unless they
/// have one of their own.
fn find_signatures<'a>(
    pdf: &'a Pdf,
    fields: &Array<'a>,
    is_signature: bool,
    depth: usize,
    seen: &mut HashSet<ObjectIdentifier>,
    found: &mut Vec<Dict<'a>>,
) {
    for field in fields.raw_iter() {
        let field = match field {
            MaybeRef::Ref(id) if !seen.insert(id.into()) => continue,
            MaybeRef::Ref(id) => pdf.xref().get::<Dict<'_>>(id.into()),
            MaybeRef::NotRef(object) => match object {
                Object::Dict(dict) => Some(dict),
                _ => None,
            },
        };
        let Some(field) = field else { continue };
        let kind = field.get::<Name<'_>>(FT);
        let is_signature = kind.map_or(is_signature, |kind| *kind == *SIG);
        if is_signature {
            found.extend(field.get::<Dict<'_>>(V));
        }
        if let Some(kids) = field.get::<Array<'_>>(KIDS).filter(|_| depth < MAX_DEPTH) {
            find_signatures(pdf, &kids, is_signature, depth + 1, seen, found);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_signature_locks_what_it_names() {
        let locks = |names: &[&str], are_open| Locks {
            lists: vec![(names.iter().map(|name| (*name).into()).collect(), are_open)],
        };
        let some = locks(&["a", "b.c"], false);
        assert!(some.contains("a") && some.contains("a.x") && some.contains("b.c"));
        assert!(!some.contains("ab") && !some.contains("b"));
        let others = locks(&["a"], true);
        assert!(!others.contains("a.x") && others.contains("b"));
        assert!(locks(&[], true).contains("anything"));
        assert!(!Locks::default().contains("a"));
    }
}
