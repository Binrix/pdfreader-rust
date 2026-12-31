//! The key of a file, and what is encrypted with which cipher.

use std::collections::HashMap;
use std::fmt;

use hayro_syntax::Filter;
use hayro_syntax::object::dict::keys::{
    CF, CFM, CRYPT, DECODE_PARMS, DP, EMBEDDED_FILE, ENCRYPT_META_DATA, F, FILTER, IDENTITY, NAME,
    STM_F, STR_F, TYPE, V, XREF,
};
use hayro_syntax::object::{Array, Dict, MaybeRef, Name, Object, Stream};

use crate::cipher::md5;
use crate::{Cipher, Error};

/// The entry that names the cipher for attachments.
const EFF: &[u8] = b"EFF";

/// The key of an encrypted file, together with the ciphers that the file uses.
#[derive(Clone, PartialEq, Eq)]
pub struct Key {
    bytes: Vec<u8>,
    strings: Cipher,
    streams: Cipher,
    /// For attachments that do not name their own.
    attachments: Cipher,
    /// Ciphers that a stream can ask for, with `None` for those that are not known here.
    named: HashMap<Vec<u8>, Option<Cipher>>,
    encrypts_metadata: bool,
    /// Whether `bytes` were too few for the cipher.
    is_filled_up: bool,
}

impl fmt::Debug for Key {
    /// Leaves out the key itself.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Key")
            .field("strings", &self.strings)
            .field("streams", &self.streams)
            .finish_non_exhaustive()
    }
}

impl Key {
    /// Adds the ciphers to the key of the file with this encryption.
    pub(crate) fn new(mut bytes: Vec<u8>, encryption: &Dict<'_>) -> Result<Self, Error> {
        // What is somewhere else would be missed here, and taken for not encrypted.
        if has_references(&Object::Dict(encryption.clone())) {
            return Err(Error::Unknown);
        }
        let version = encryption.get::<u8>(V).ok_or(Error::Unknown)?;
        let key = match version {
            1 | 2 => Self {
                bytes,
                strings: Cipher::Rc4,
                streams: Cipher::Rc4,
                attachments: Cipher::Rc4,
                named: HashMap::new(),
                encrypts_metadata: true,
                is_filled_up: false,
            },
            4 | 5 => {
                // No standard says so, but there are such files, and hayro and pdf.js read them.
                let is_filled_up = version == 4 && bytes.len() < 16;
                if is_filled_up {
                    bytes.resize(16, 0);
                }
                let named = named_ciphers(encryption);
                let cipher = |entry| match encryption.get::<Name<'_>>(entry) {
                    Some(name) => cipher_named(&named, &name),
                    None => Ok(Cipher::None),
                };
                let streams = cipher(STM_F)?;
                Self {
                    bytes,
                    strings: cipher(STR_F)?,
                    streams,
                    attachments: match encryption.contains_key(EFF) {
                        true => cipher(EFF)?,
                        false => streams,
                    },
                    named,
                    encrypts_metadata: encryption.get(ENCRYPT_META_DATA).unwrap_or(true),
                    is_filled_up,
                }
            }
            _ => return Err(Error::Unknown),
        };
        let mut ciphers = key.named.values().flatten();
        let is_too_short = key.bytes.len() != 32 && ciphers.any(|c| *c == Cipher::Aes256);
        if is_too_short {
            return Err(Error::Unknown);
        }
        Ok(key)
    }

    /// Returns what strings are encrypted with, unless they are in a stream of packed objects.
    pub fn strings(&self) -> Cipher {
        self.strings
    }

    /// Returns what streams are encrypted with that have nothing special about them.
    pub fn streams(&self) -> Cipher {
        self.streams
    }

    /// Returns whether objects may be packed together into a stream, and not have their strings
    /// encrypted one by one.
    ///
    /// That is so if both use the same cipher, because nothing may get a weaker one. The PDF reader
    /// of Windows does not open packed files whose key has been filled up.
    pub fn packs(&self) -> bool {
        self.strings == self.streams && !self.is_filled_up
    }

    /// Returns whether the metadata of the document is encrypted like any other stream, and not
    /// left for everybody to read.
    pub fn encrypts_metadata(&self) -> bool {
        self.encrypts_metadata
    }

    /// Returns what `stream` is encrypted with. `is_metadata` tells whether it is the metadata of
    /// the whole document.
    ///
    /// # Errors
    ///
    /// Returns [`Error::Unknown`] if that is not known for certain.
    pub fn cipher_of(&self, stream: &Stream<'_>, is_metadata: bool) -> Result<Cipher, Error> {
        let dict = stream.dict();
        let kind = dict.get::<Name<'_>>(TYPE);
        if kind.as_deref() == Some(XREF) {
            return Ok(Cipher::None);
        }
        if stream.filters().contains(&Filter::Crypt) {
            return self.cipher_named_in(dict);
        }
        if is_metadata && !self.encrypts_metadata {
            return Ok(Cipher::None);
        }
        // The standard asks for one cipher, and programs that write such files name it in the
        // stream. Without that, hayro and others take the usual one.
        if kind.as_deref() == Some(EMBEDDED_FILE) && self.attachments != self.streams {
            return Err(Error::Unknown);
        }
        Ok(self.streams)
    }

    /// Returns the cipher that a stream with this dictionary names itself.
    fn cipher_named_in(&self, dict: &Dict<'_>) -> Result<Cipher, Error> {
        let (first, parameters) = match dict.get::<Object<'_>>(FILTER) {
            Some(Object::Name(name)) => (Some(name), dict.get::<Dict<'_>>(DECODE_PARMS)),
            Some(Object::Array(names)) => {
                let parameters = dict.get::<Array<'_>>(DECODE_PARMS);
                let first = parameters.and_then(|all| all.flex_iter().next::<Dict<'_>>());
                (names.flex_iter().next::<Name<'_>>(), first)
            }
            _ => (None, None),
        };
        // The standard has it nowhere else, and the other two entries are for small images.
        let is_usual = first.as_deref() == Some(CRYPT);
        if !is_usual || dict.contains_key(F) || dict.contains_key(DP) {
            return Err(Error::Unknown);
        }
        match parameters.and_then(|parameters| parameters.get::<Name<'_>>(NAME)) {
            Some(name) => cipher_named(&self.named, &name),
            None => Ok(Cipher::None),
        }
    }

    /// Encrypts a string or the data of a stream, as a part of the object with this `number` and
    /// `generation`.
    ///
    /// With AES, every result is a different one, because it starts with random numbers.
    ///
    /// # Errors
    ///
    /// Returns [`Error::NoRandomNumbers`] if the system has none.
    pub fn encrypt(
        &self,
        cipher: Cipher,
        number: u32,
        generation: u16,
        data: &[u8],
    ) -> Result<Vec<u8>, Error> {
        match cipher {
            Cipher::None => Ok(data.to_vec()),
            Cipher::Aes256 => cipher.encrypt(&self.bytes, data),
            Cipher::Rc4 | Cipher::Aes128 => {
                // Algorithm 1: another key for each object.
                let salt: &[u8] = match cipher {
                    Cipher::Aes128 => b"sAlT",
                    _ => b"",
                };
                let number = &number.to_le_bytes()[..3];
                let hash = md5(&[&self.bytes, number, &generation.to_le_bytes(), salt]);
                let length = (self.bytes.len() + 5).min(16);
                cipher.encrypt(&hash[..length], data)
            }
        }
    }
}

/// Reads what the names in `/CF` stand for.
fn named_ciphers(encryption: &Dict<'_>) -> HashMap<Vec<u8>, Option<Cipher>> {
    let Some(filters) = encryption.get::<Dict<'_>>(CF) else {
        return HashMap::new();
    };
    let cipher = |name: &Name<'_>| {
        let filter = filters.get::<Dict<'_>>(name.as_ref())?;
        match filter.get::<Name<'_>>(CFM)?.as_ref() {
            b"V2" => Some(Cipher::Rc4),
            b"AESV2" => Some(Cipher::Aes128),
            b"AESV3" => Some(Cipher::Aes256),
            // Even `None` would mean here that somebody else has encrypted it.
            _ => None,
        }
    };
    let names = filters.keys();
    names.map(|name| (name.to_vec(), cipher(&name))).collect()
}

fn cipher_named(named: &HashMap<Vec<u8>, Option<Cipher>>, name: &[u8]) -> Result<Cipher, Error> {
    if name == IDENTITY {
        return Ok(Cipher::None);
    }
    named.get(name).copied().flatten().ok_or(Error::Unknown)
}

/// Returns whether anything in `object` refers to another object.
fn has_references(object: &Object<'_>) -> bool {
    let is_reference = |value: MaybeRef<Object<'_>>| match value {
        MaybeRef::Ref(_) => true,
        MaybeRef::NotRef(object) => has_references(&object),
    };
    match object {
        Object::Dict(dict) => dict.entries().any(|(_, value)| is_reference(value)),
        Object::Array(array) => Array::raw_iter(array).any(is_reference),
        _ => false,
    }
}
