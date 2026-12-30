//! Finds out whether somebody has signed a file.

use std::collections::HashSet;

use hayro_syntax::Pdf;
use hayro_syntax::object::dict::keys::{ACRO_FORM, DOCMDP, FIELDS, FT, KIDS, PERMS, SIG, V};
use hayro_syntax::object::{Array, Dict, MaybeRef, Name, Object, ObjectIdentifier};

/// How deep fields can be nested. No form comes close to it.
const MAX_DEPTH: usize = 32;

/// Returns whether the file has a signature, and not just a field for one.
pub fn is_signed(pdf: &Pdf) -> bool {
    let Some(catalog) = pdf.xref().get::<Dict<'_>>(pdf.xref().root_id()) else {
        return false;
    };
    // Others in there are by programs, such as the one that turns on more features in the free
    // reader of Adobe.
    let permissions = catalog.get::<Dict<'_>>(PERMS);
    if permissions.is_some_and(|permissions| permissions.contains_key(DOCMDP)) {
        return true;
    }
    let form = catalog.get::<Dict<'_>>(ACRO_FORM);
    let fields = form.and_then(|form| form.get::<Array<'_>>(FIELDS));
    fields.is_some_and(|fields| has_signature(pdf, &fields, false, 0, &mut HashSet::new()))
}

/// Looks for a signature in `fields`, which take their kind from the field above them unless they
/// have one of their own.
fn has_signature(
    pdf: &Pdf,
    fields: &Array<'_>,
    is_signature: bool,
    depth: usize,
    seen: &mut HashSet<ObjectIdentifier>,
) -> bool {
    fields.raw_iter().any(|field| {
        let field = match field {
            MaybeRef::Ref(id) if !seen.insert(id.into()) => return false,
            MaybeRef::Ref(id) => pdf.xref().get::<Dict<'_>>(id.into()),
            MaybeRef::NotRef(object) => match object {
                Object::Dict(dict) => Some(dict),
                _ => None,
            },
        };
        let Some(field) = field else { return false };
        let kind = field.get::<Name<'_>>(FT);
        let is_signature = kind.map_or(is_signature, |kind| *kind == *SIG);
        if is_signature && field.get::<Dict<'_>>(V).is_some() {
            return true;
        }
        let kids = field.get::<Array<'_>>(KIDS).filter(|_| depth < MAX_DEPTH);
        kids.is_some_and(|kids| has_signature(pdf, &kids, is_signature, depth + 1, seen))
    })
}
