//! `/ID`: two strings that tell files apart. The first stays, the second is new in each version.

use std::hash::{DefaultHasher, Hasher};

use hayro_syntax::object::dict::keys::ID;
use hayro_syntax::object::{Array, Dict, String as PdfString};

use crate::write;

/// Returns the string in `trailer` that stays the same in all versions of a file.
pub fn first(trailer: &Dict<'_>) -> Option<Vec<u8>> {
    let id = trailer.get::<Array<'_>>(ID)?;
    Some(id.flex_iter().next::<PdfString<'_>>()?.to_vec())
}

/// Writes the entry for a version whose content has gone into `content`; a file without a
/// `first` string starts with this version.
///
/// The strings keep nothing secret and only have to differ, so any hash will do.
pub fn write(out: &mut Vec<u8>, first: Option<&[u8]>, mut content: DefaultHasher) {
    let half = content.finish();
    content.write_u8(0);
    let second = [half.to_be_bytes(), content.finish().to_be_bytes()];
    let second = second.as_flattened();
    out.extend(b"/ID[");
    write::string(out, first.unwrap_or(second));
    write::string(out, second);
    out.push(b']');
}
