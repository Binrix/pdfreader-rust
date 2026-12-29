//! Tells whether a password is the one of the owner.
//!
//! An encrypted file has two passwords: one for its users, who have to keep to its bans, and one
//! for its owner, who may do everything. hayro opens the file with either of them and does not
//! tell which one it was. So the password is checked here once more, against the owner's only.
//!
//! Nothing here concludes that a password is the owner's because it is not the user's. If
//! anything is missing or unusual, it is not the owner's.

use hayro_interpret::hayro_syntax::Pdf;
use hayro_interpret::hayro_syntax::object::dict::keys::{
    ENCRYPT_META_DATA, LENGTH, O, OE, P, R, U, V,
};
use hayro_interpret::hayro_syntax::object::{Dict, String as PdfString};

use crate::crypto::{md5, rc4};
use crate::nav::encode_pdf_doc;

/// Fills up passwords that are shorter than 32 bytes, as the PDF standard has it.
const PADDING: [u8; 32] = [
    0x28, 0xBF, 0x4E, 0x5E, 0x4E, 0x75, 0x8A, 0x41, 0x64, 0x00, 0x4E, 0x56, 0xFF, 0xFA, 0x01, 0x08,
    0x2E, 0x2E, 0x00, 0xB6, 0xD0, 0x68, 0x3E, 0x80, 0x2F, 0x0C, 0xA9, 0xFE, 0x64, 0x53, 0x69, 0x7A,
];

/// Returns whether `password` is the one of the owner.
///
/// `encryption` is the dictionary as it is in the file: hayro would decrypt its strings, which
/// are not encrypted. `id` is the first half of the `/ID` of the file.
///
/// If the owner has the same password as the users, it is the owner's as well. The empty one
/// never is, because with it nobody has proven anything.
pub fn is_owner_password(encryption: &Dict<'_>, id: &[u8], password: &str) -> bool {
    if password.is_empty() {
        return false;
    }
    let is_owner = match encryption.get::<u8>(R) {
        Some(revision @ 2..=4) => Rev234::read(encryption, id, revision)
            .zip(encode_pdf_doc(password))
            .map(|(encryption, password)| encryption.is_owner_password(&password)),
        Some(revision @ 5..=6) => opens_for_owner(encryption, revision, password),
        _ => None,
    };
    is_owner.unwrap_or(false)
}

/// The encryption with RC4 or AES-128. The numbers of the algorithms are those of ISO 32000-2.
struct Rev234<'a> {
    revision: u8,
    /// Bytes of the key of the file.
    key_length: usize,
    owner: PdfString<'a>,
    user: PdfString<'a>,
    permissions: u32,
    id: &'a [u8],
    encrypts_metadata: bool,
}

impl<'a> Rev234<'a> {
    fn read(encryption: &Dict<'a>, id: &'a [u8], revision: u8) -> Option<Self> {
        let bits = |default| encryption.get::<u16>(LENGTH).unwrap_or(default);
        let key_length = match encryption.get::<u8>(V)? {
            1 => 5,
            2 => bits(40) / 8,
            4 => bits(128) / 8,
            _ => return None,
        };
        (1..=16).contains(&key_length).then_some(Self {
            revision,
            key_length: key_length.into(),
            owner: encryption.get(O)?,
            user: encryption.get(U)?,
            permissions: encryption.get::<i64>(P)? as u32,
            id,
            encrypts_metadata: encryption.get(ENCRYPT_META_DATA).unwrap_or(true),
        })
    }

    /// Algorithm 7: the password of the owner decrypts the one of the user.
    fn is_owner_password(&self, password: &[u8]) -> bool {
        let mut key = md5(&padded(password));
        if self.revision >= 3 {
            for _ in 0..50 {
                key = md5(&key);
            }
        }
        // In revision 2 a key always has 5 bytes, whatever the file says.
        let length = if self.revision == 2 {
            5
        } else {
            self.key_length
        };
        let mut user_password = self.owner.to_vec();
        self.repeat_rc4(&key[..length], &mut user_password, true);
        self.is_user_password(&user_password)
    }

    /// Algorithms 2 and 6: the password of the user leads to the key of the file.
    fn is_user_password(&self, password: &[u8]) -> bool {
        let mut input = padded(password).to_vec();
        input.extend(&*self.owner);
        input.extend(self.permissions.to_le_bytes());
        input.extend(self.id);
        if self.revision >= 4 && !self.encrypts_metadata {
            input.extend([0xFF; 4]);
        }
        let mut key = md5(&input);
        if self.revision >= 3 {
            for _ in 0..50 {
                key = md5(&key[..self.key_length]);
            }
        }
        let key = &key[..self.key_length];
        if self.revision == 2 {
            let mut check = PADDING;
            self.repeat_rc4(key, &mut check, false);
            return *self.user == check;
        }
        let mut check = md5(&[&PADDING, self.id].concat());
        self.repeat_rc4(key, &mut check, false);
        // Whatever comes after these 16 bytes has no meaning.
        self.user.starts_with(&check)
    }

    /// Applies RC4 once, or from revision 3 on 20 times with a different key each time.
    fn repeat_rc4(&self, key: &[u8], data: &mut [u8], is_backwards: bool) {
        let rounds = if self.revision == 2 { 1 } else { 20 };
        for i in 0..rounds {
            let round = if is_backwards { rounds - 1 - i } else { i };
            let key: Vec<u8> = key.iter().map(|byte| byte ^ round).collect();
            rc4(&key, data);
        }
    }
}

fn padded(password: &[u8]) -> [u8; 32] {
    let mut out = [0; 32];
    let bytes = password.iter().chain(&PADDING);
    for (to, from) in out.iter_mut().zip(bytes) {
        *to = *from;
    }
    out
}

/// Checks a password for AES-256, or returns `None` if a part of the encryption is missing.
///
/// That takes three more hashes and AES, all of which hayro has. So it gets to open an empty
/// file with the same passwords, but without `/UE`, the key of the file for the users. Only the
/// owner can open that one.
fn opens_for_owner(encryption: &Dict<'_>, revision: u8, password: &str) -> Option<bool> {
    let hex = |key: &[u8], length: usize| {
        let string = encryption.get::<PdfString<'_>>(key)?;
        // Some programs append zeros.
        let bytes = string.get(..length)?;
        Some(bytes.iter().map(|b| format!("{b:02x}")).collect::<String>())
    };
    let (owner, user, key) = (hex(O, 48)?, hex(U, 48)?, hex(OE, 32)?);
    let catalog = "%PDF-2.0\n1 0 obj<</Type/Catalog/Pages 2 0 R>>endobj\n";
    let pages = "2 0 obj<</Type/Pages/Kids[]/Count 0>>endobj\n";
    let file = format!(
        "{catalog}{pages}xref\n0 3\n0000000000 65535 f \n0000000009 00000 n \n{:010} 00000 n \n\
         trailer<</Size 3/Root 1 0 R/Encrypt<</Filter/Standard/V 5/R {revision}/P 0\
         /O<{owner}>/U<{user}>/OE<{key}>>>>>\nstartxref\n{}\n%%EOF",
        catalog.len(),
        catalog.len() + pages.len(),
    );
    let opens = |password| Pdf::new_with_password(file.clone().into_bytes(), password).is_ok();
    // hayro tries the empty password as well, and a file that opens with that proves nothing.
    Some(opens(password) && !opens(""))
}
