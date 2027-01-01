//! The encryption of PDF files, by the rules of ISO 32000-2.
//!
//! [`Encryption`] is what a file says about how it is encrypted. A password turns it into the
//! [`Key`] of the file, which encrypts whatever is written into it. hayro has the same rules to
//! read files, but keeps them to itself and cannot encrypt.
//!
//! All ciphers and hashes are those of RustCrypto, and random numbers come from the system. Here
//! are only the rules of the standard: how a password leads to the key, and what is encrypted
//! with which cipher. RC4 and MD5 have been broken for a long time. They are only used for files
//! that are encrypted with them already.
//!
//! Nothing here is ever put into a message: neither a password nor a key.

mod cipher;
mod encoding;
mod encryption;
mod key;
mod password;

pub use cipher::{Cipher, random};
pub use encoding::{decode_text, encode_text, pdf_doc_char};
pub use encryption::Encryption;
pub use key::Key;

use std::fmt;

/// Error returned if something cannot be encrypted.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum Error {
    /// The file is encrypted in a way that is not known here, or contradicts itself.
    Unknown,
    /// The password leads to no key that fits what the file has to check it.
    WrongKey,
    /// The system gives no random numbers.
    NoRandomNumbers,
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Unknown => "unknown encryption",
            Self::WrongKey => "the password does not lead to the key of the file",
            Self::NoRandomNumbers => "the system gives no random numbers",
        })
    }
}

impl std::error::Error for Error {}
