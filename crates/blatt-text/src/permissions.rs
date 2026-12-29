//! What a document lets its readers do.
//!
//! hayro reads this only to decrypt the file and keeps it to itself, together with the trailer
//! that leads there. So the trailer is read here once more. It is never encrypted, and neither
//! are the numbers in the dictionary for the encryption.

use hayro_interpret::hayro_syntax::object::dict::keys::{ENCRYPT, FILTER, P, TYPE};
use hayro_interpret::hayro_syntax::object::{
    Dict, FromBytes, MaybeRef, Name, Number, ObjectIdentifier,
};
use hayro_interpret::hayro_syntax::xref::XRef;

/// What the author of a document lets its readers do.
///
/// Only an encrypted file can forbid anything. Whoever opens it with the password of its owner may
/// do everything all the same, but here files are opened without a password.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Permissions {
    pub print: bool,
    /// Whether text may leave the document. Searching and selecting it is not meant.
    pub copy: bool,
}

impl Permissions {
    /// The permissions of a file that forbids nothing.
    pub const ALL: Self = Self {
        print: true,
        copy: true,
    };

    /// Reads the flags of `/P`, of which the PDF standard counts the lowest as bit 1.
    ///
    /// Two more bits change nothing here. Without bit 12 a document may still be printed as a
    /// picture, which is all that Blatt does, and bit 10 is about programs that read it aloud.
    fn from_flags(flags: u32) -> Self {
        let is_set = |bit: u32| flags & 1 << (bit - 1) != 0;
        Self {
            print: is_set(3),
            copy: is_set(5),
        }
    }
}

/// Most bytes to read as the value of an `/Encrypt` that may be none.
const ENCRYPTION_LIMIT: usize = 4096;

/// Reads what the file `data` allows; `xref` finds its objects.
pub fn read(data: &[u8], xref: &XRef) -> Permissions {
    let flags = match trailer(data) {
        // Without the entry the file is not encrypted, whatever else its bytes look like.
        Some(trailer) => trailer.get_raw(ENCRYPT).and_then(|e| flags(e, xref)),
        // Then hayro has pieced the document together from what it has found in the file.
        None => find_flags(data, xref),
    };
    flags.map_or(Permissions::ALL, Permissions::from_flags)
}

/// Returns the trailer that the end of the file points to, or `None` if that is damaged.
///
/// It is the one that hayro uses. The trailers of older versions of the file no longer count.
fn trailer(data: &[u8]) -> Option<Dict<'_>> {
    let start = b"startxref";
    let number = data.get(rfind(data, start)? + start.len()..)?;
    let position = Number::from_bytes(skip_space(number))?.as_i64();
    let section = skip_space(data.get(usize::try_from(position).ok()?..)?);
    if let Some(table) = section.strip_prefix(b"xref") {
        let is_entry = |b: &u8| is_space(*b) || matches!(b, b'0'..=b'9' | b'n' | b'f');
        let end = table.iter().position(|b| !is_entry(b))?;
        return Dict::from_bytes(skip_space(table[end..].strip_prefix(b"trailer")?));
    }
    // Otherwise it is a stream, whose dictionary is the trailer as well.
    ObjectIdentifier::from_bytes(section)?;
    let keyword = b"obj";
    let body = &section[find(section, keyword)? + keyword.len()..];
    let dict = Dict::from_bytes(skip_space(body))?;
    let is_trailer = dict.get::<Name<'_>>(TYPE).as_deref() == Some(b"XRef");
    is_trailer.then_some(dict)
}

/// Looks through the whole file for the last `/Encrypt` that leads to something sensible.
fn find_flags(data: &[u8], xref: &XRef) -> Option<u32> {
    let key = b"/Encrypt";
    let mut rest = data;
    while let Some(at) = rfind(rest, key) {
        rest = &data[..at];
        let value = &data[at + key.len()..];
        let value = &value[..value.len().min(ENCRYPTION_LIMIT)];
        // Longer names go on here, such as `/EncryptMetadata`.
        let ends_name = |b: &u8| is_space(*b) || matches!(b, b'<' | b'%');
        if value.first().is_some_and(ends_name)
            && let Some(encryption) = MaybeRef::from_bytes(skip_space(value))
            && let Some(flags) = flags(encryption, xref)
        {
            return Some(flags);
        }
    }
    None
}

/// Returns `/P` from the value of `/Encrypt`, or `None` if that does not describe an encryption.
fn flags(encryption: MaybeRef<Dict<'_>>, xref: &XRef) -> Option<u32> {
    let dict = match encryption {
        MaybeRef::Ref(reference) => xref.get(reference.into())?,
        MaybeRef::NotRef(dict) => dict,
    };
    // hayro opens no file with another one, which could mean anything by `/P`.
    let is_standard = dict.get::<Name<'_>>(FILTER).as_deref() == Some(b"Standard");
    // 32 bits, which some programs write with a sign and some without.
    let flags = dict.get::<i64>(P)? as u32;
    is_standard.then_some(flags)
}

fn find(data: &[u8], needle: &[u8]) -> Option<usize> {
    data.windows(needle.len()).position(|w| w == needle)
}

fn rfind(data: &[u8], needle: &[u8]) -> Option<usize> {
    data.windows(needle.len()).rposition(|w| w == needle)
}

/// Returns `data` from the first byte on that is neither white space nor in a comment.
fn skip_space(mut data: &[u8]) -> &[u8] {
    loop {
        let start = data.iter().position(|b| !is_space(*b));
        data = &data[start.unwrap_or(data.len())..];
        if data.first() != Some(&b'%') {
            return data;
        }
        let end = data.iter().position(|b| matches!(b, b'\r' | b'\n'));
        data = &data[end.unwrap_or(data.len())..];
    }
}

fn is_space(byte: u8) -> bool {
    matches!(byte, 0 | b'\t' | b'\n' | 12 | b'\r' | b' ')
}
