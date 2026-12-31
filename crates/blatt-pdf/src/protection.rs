//! Encrypts what gets into an encrypted file.
//!
//! hayro decrypts all that it reads, and every object is first written as if the file were not
//! encrypted. Only when it is complete, its strings and data are encrypted here, with the number
//! that the object has in the new file. So there is no string that somebody could forget.

use std::borrow::Cow;

use blatt_crypt::{Cipher, Encryption, Error, Key};
use blatt_file::PdfFile;
use hayro_syntax::Pdf;
use hayro_syntax::object::dict::keys::{METADATA, TYPE};
use hayro_syntax::object::{Dict, FromBytes, Name, Object, ObjectIdentifier, Stream};

use crate::write::{self, Reference, Unchanged};
use crate::{EditError, find};

impl From<Error> for EditError {
    fn from(e: Error) -> Self {
        match e {
            Error::WrongKey => Self::WrongKey,
            Error::NoRandomNumbers => Self::NoRandomNumbers,
            _ => Self::Encrypted,
        }
    }
}

/// How the opened file is encrypted, which goes for every new version of it.
#[derive(Debug)]
pub struct Protection {
    pub key: Key,
    /// The value of `/Encrypt`, which stays the same and is never encrypted itself.
    pub dict: Vec<u8>,
    /// The first half of `/ID`, without which a password may not lead to the key.
    pub id: Vec<u8>,
    /// The object with the metadata of the document, which some files leave readable.
    metadata: Option<ObjectIdentifier>,
}

impl Protection {
    /// Finds the encryption of an encrypted file that hayro has opened as `pdf`.
    ///
    /// # Errors
    ///
    /// Returns [`EditError::Encrypted`] or [`EditError::WrongKey`] if nothing could be written the
    /// way that the file asks for.
    pub fn find(file: &PdfFile, pdf: &Pdf) -> Result<Self, EditError> {
        // If only an older part of the file says that it is encrypted, there is nothing here.
        let encryption = Encryption::find(file.data(), pdf.xref()).ok_or(EditError::Encrypted)?;
        let mut dict = Vec::new();
        let value = Object::Dict(encryption.dict().clone());
        write::object(&mut dict, &value, &mut Unchanged::default());
        let catalog = pdf.xref().get::<Dict<'_>>(pdf.xref().root_id());
        Ok(Self {
            key: encryption.unlock(file.password())?,
            dict,
            id: encryption.id().to_vec(),
            metadata: catalog
                .and_then(|catalog| catalog.get_ref(METADATA))
                .map(Into::into),
        })
    }

    /// Encrypts the strings in `body`, which this crate has written as the object `reference`.
    pub fn strings(&self, reference: Reference, body: &[u8]) -> Result<Vec<u8>, EditError> {
        let mut out = Vec::with_capacity(2 * body.len());
        let mut rest = body;
        // Names do not have this character, and streams come without their data.
        while let Some(start) = rest.iter().position(|byte| *byte == b'(') {
            let (before, string) = rest.split_at(start);
            let (text, after) = write::read_string(string);
            out.extend(before);
            write::string(&mut out, &self.data(self.key.strings(), reference, &text)?);
            rest = after;
        }
        out.extend(rest);
        Ok(out)
    }

    /// Encrypts `data`, which belongs to the object `reference`.
    pub fn data(
        &self,
        cipher: Cipher,
        reference: Reference,
        data: &[u8],
    ) -> Result<Vec<u8>, EditError> {
        let Reference { number, generation } = reference;
        Ok(self.key.encrypt(cipher, number, generation, data)?)
    }

    /// Returns what the object `id` is encrypted with if it gets other data, and does not name a
    /// cipher itself any more.
    pub fn usual_cipher(&self, id: ObjectIdentifier) -> Cipher {
        if self.metadata == Some(id) && !self.key.encrypts_metadata() {
            Cipher::None
        } else {
            self.key.streams()
        }
    }

    /// Returns the data of a stream in the opened `file` as anybody can read it, and what it has
    /// to be encrypted with again.
    fn read<'a>(
        &self,
        file: &'a [u8],
        stream: &Stream<'a>,
    ) -> Result<(Cow<'a, [u8]>, Cipher), EditError> {
        let is_metadata = self.metadata == Some(stream.obj_id());
        if !self.key.encrypts_metadata()
            && !is_metadata
            && let Some(data) = readable_metadata(file, stream)
        {
            return Ok((data, Cipher::None));
        }
        let cipher = self.key.cipher_of(stream, is_metadata)?;
        match stream.raw_data() {
            data @ Cow::Owned(_) => Ok((data, cipher)),
            // hayro does not take the file for encrypted, so this may be anything.
            Cow::Borrowed(_) => Err(EditError::Encrypted),
        }
    }
}

/// Returns the data of a stream in the opened `file` as anybody can read it, and what it has to be
/// encrypted with again.
pub fn read<'a>(
    protection: Option<&Protection>,
    file: &'a [u8],
    stream: &Stream<'a>,
) -> Result<(Cow<'a, [u8]>, Cipher), EditError> {
    match protection {
        Some(protection) => protection.read(file, stream),
        None => match stream.raw_data() {
            data @ Cow::Borrowed(_) => Ok((data, Cipher::None)),
            // Only what hayro had to decrypt is a copy.
            Cow::Owned(_) => Err(EditError::Encrypted),
        },
    }
}

/// Returns the data of a stream if that is metadata which is not encrypted.
///
/// In files that leave the metadata of the document readable, some programs do the same with the
/// metadata of its parts, and others do not. hayro takes all of that for encrypted.
fn readable_metadata<'a>(file: &'a [u8], stream: &Stream<'a>) -> Option<Cow<'a, [u8]>> {
    let dict = stream.dict();
    if dict.get::<Name<'_>>(TYPE).as_deref() != Some(METADATA) {
        return None;
    }
    // Read once more on its own, hayro does not know that the file is encrypted.
    let position = (dict.data().as_ptr() as usize).checked_sub(file.as_ptr() as usize)?;
    let stream = Stream::from_bytes(file.get(position..)?)?;
    let text = stream.decoded_data().ok()?;
    find(&text, b"<rdf:RDF").map(|_| stream.raw_data())
}
