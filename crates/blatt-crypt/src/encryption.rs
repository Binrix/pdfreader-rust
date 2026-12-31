//! What a file says about its encryption.
//!
//! hayro reads this only to decrypt the file and keeps it to itself, together with the trailer
//! that leads there. So the trailer is read here once more. It is never encrypted, and neither
//! is anything in the dictionary for the encryption.

use hayro_syntax::object::dict::keys::{ENCRYPT, FILTER, ID, P, R, TYPE};
use hayro_syntax::object::{
    Array, Dict, FromBytes, MaybeRef, Name, Number, ObjectIdentifier, String as PdfString,
};
use hayro_syntax::xref::XRef;

use crate::password;
use crate::{Error, Key};

/// Most bytes to read as the value of an `/Encrypt` that may be none.
const LIMIT: usize = 4096;

/// How a file is encrypted.
pub struct Encryption<'a> {
    /// The dictionary as it is in the file, with all of its strings.
    dict: Dict<'a>,
    /// `/P`: 32 bits, which some programs write with a sign and some without.
    flags: u32,
    /// `/R`, which decides what the flags mean.
    revision: u8,
    /// The first half of the `/ID` of the file, which is a part of the older encryptions.
    id: Vec<u8>,
}

impl<'a> Encryption<'a> {
    /// Finds the encryption of the file `data`, or returns `None` if it has none; `xref` finds
    /// its objects.
    pub fn find(data: &'a [u8], xref: &'a XRef) -> Option<Self> {
        let Some(trailer) = trailer(data) else {
            // Then hayro has pieced the document together from what it has found in the file.
            return search(data, xref);
        };
        // Without the entry the file is not encrypted, whatever else its bytes look like.
        let encryption = Self::read(trailer.get_raw(ENCRYPT)?, xref)?;
        let id = trailer.get::<Array<'_>>(ID);
        let first = id.and_then(|id| id.flex_iter().next::<PdfString<'_>>());
        Some(Self {
            id: first.map_or_else(Vec::new, |id| id.to_vec()),
            ..encryption
        })
    }

    /// Reads the value of `/Encrypt`, or returns `None` if that does not describe an encryption.
    fn read(value: MaybeRef<Dict<'a>>, xref: &'a XRef) -> Option<Self> {
        let dict = match value {
            MaybeRef::Ref(reference) => xref.get(reference.into())?,
            MaybeRef::NotRef(dict) => dict,
        };
        // Read once more on its own, because hayro decrypts the strings of all objects.
        let dict = Dict::from_bytes(dict.data())?;
        // hayro opens no file with another one, which could mean anything by `/P`.
        let is_standard = dict.get::<Name<'_>>(FILTER).as_deref() == Some(b"Standard");
        let flags = dict.get::<i64>(P)? as u32;
        let revision = dict.get::<u8>(R).unwrap_or_default();
        is_standard.then_some(Self {
            dict,
            flags,
            revision,
            id: Vec::new(),
        })
    }

    /// Returns the dictionary, whose strings are not encrypted.
    pub fn dict(&self) -> &Dict<'a> {
        &self.dict
    }

    /// Returns the first half of the `/ID` of the file, or nothing if it has none.
    pub fn id(&self) -> &[u8] {
        &self.id
    }

    /// Returns the bits of `/P`, which tell what those may do who are not the owner.
    pub fn flags(&self) -> u32 {
        self.flags
    }

    /// Returns `/R`, or 0 if the file does not tell it.
    pub fn revision(&self) -> u8 {
        self.revision
    }

    /// Returns whether `password` is the one of the owner, who may do everything.
    ///
    /// An encrypted file has two passwords: one for its users, who have to keep to its bans, and
    /// one for its owner. hayro opens the file with either of them and does not tell which one it
    /// was. So the password is checked here once more, against the owner's only.
    ///
    /// Nothing concludes that a password is the owner's because it is not the user's. If anything
    /// is missing or unusual, it is not the owner's. If the owner has the same password as the
    /// users, it is the owner's as well. The empty one never is, because with it nobody has
    /// proven anything.
    pub fn is_owner_password(&self, password: &str) -> bool {
        !password.is_empty() && password::is_owner(&self.dict, self.flags, &self.id, password)
    }

    /// Returns the key of the file, to which the password of a user or the owner leads.
    ///
    /// Like hayro, this tries the empty password as well.
    ///
    /// # Errors
    ///
    /// Returns [`Error::WrongKey`] unless the key fits what the file has to check it, and
    /// [`Error::Unknown`] if the file uses anything that is not known here.
    pub fn unlock(&self, password: &str) -> Result<Key, Error> {
        let key = [password, ""]
            .into_iter()
            .find_map(|password| password::file_key(&self.dict, self.flags, &self.id, password));
        Key::new(key.ok_or(Error::WrongKey)?, &self.dict)
    }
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
fn search<'a>(data: &'a [u8], xref: &'a XRef) -> Option<Encryption<'a>> {
    let key = b"/Encrypt";
    let mut rest = data;
    while let Some(at) = rfind(rest, key) {
        rest = &data[..at];
        let value = &data[at + key.len()..];
        let value = &value[..value.len().min(LIMIT)];
        // Longer names go on here, such as `/EncryptMetadata`.
        let ends_name = |b: &u8| is_space(*b) || matches!(b, b'<' | b'%');
        if value.first().is_some_and(ends_name)
            && let Some(value) = MaybeRef::from_bytes(skip_space(value))
            && let Some(encryption) = Encryption::read(value, xref)
        {
            return Some(encryption);
        }
    }
    None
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
