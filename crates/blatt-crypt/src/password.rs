//! How a password leads to the key of a file. The numbers of the algorithms are those of
//! ISO 32000-2.
//!
//! If anything is missing or unusual, there is no key.

use hayro_syntax::object::dict::keys::{ENCRYPT_META_DATA, LENGTH, O, OE, PERMS, R, U, UE, V};
use hayro_syntax::object::{Dict, String as PdfString};
use sha2::{Digest, Sha256, Sha384, Sha512};

use crate::cipher::{BLOCK, decrypt_block, decrypt_key, encrypt_blocks, md5, rc4};
use crate::encoding::encode_pdf_doc;

/// Fills up passwords that are shorter than 32 bytes, as the PDF standard has it.
const PADDING: [u8; 32] = [
    0x28, 0xBF, 0x4E, 0x5E, 0x4E, 0x75, 0x8A, 0x41, 0x64, 0x00, 0x4E, 0x56, 0xFF, 0xFA, 0x01, 0x08,
    0x2E, 0x2E, 0x00, 0xB6, 0xD0, 0x68, 0x3E, 0x80, 0x2F, 0x0C, 0xA9, 0xFE, 0x64, 0x53, 0x69, 0x7A,
];
/// Most bytes of a password that count for AES-256.
const LONGEST: usize = 127;

/// Returns the key of the file if `password` is the one of a user or the owner, and if the key
/// fits what the file has to check it.
///
/// `encryption` is the dictionary as it is in the file: hayro would decrypt its strings, which
/// are not encrypted. `flags` are its `/P`, and `id` is the first half of the `/ID` of the file.
pub fn file_key(encryption: &Dict<'_>, flags: u32, id: &[u8], password: &str) -> Option<Vec<u8>> {
    match encryption.get::<u8>(R)? {
        revision @ 2..=4 => {
            let rules = Rev234::read(encryption, revision, flags, id)?;
            let password = encode_pdf_doc(password)?;
            let key = rules.user_key(&password);
            key.or_else(|| rules.owner_key(&password))
        }
        revision @ 5..=6 => {
            let rules = Rev56::read(encryption, revision)?;
            let password = password_56(password);
            // The other way round than above, as hayro has it: some files have two keys.
            let key = rules.owner_key(password);
            let key = key.or_else(|| rules.user_key(password))?;
            // That the password is right does not yet tell that the key is, too.
            is_proven(encryption, &key).then(|| key.to_vec())
        }
        _ => None,
    }
}

/// Returns whether `password` is the one of the owner. The other parameters are those of
/// [`file_key`].
pub fn is_owner(encryption: &Dict<'_>, flags: u32, id: &[u8], password: &str) -> bool {
    let is_owner = || match encryption.get::<u8>(R)? {
        revision @ 2..=4 => {
            let rules = Rev234::read(encryption, revision, flags, id)?;
            rules.owner_key(&encode_pdf_doc(password)?).map(|_| ())
        }
        revision @ 5..=6 => {
            let rules = Rev56::read(encryption, revision)?;
            rules.owner_key(password_56(password)).map(|_| ())
        }
        _ => None,
    };
    is_owner().is_some()
}

/// The encryption with RC4 or AES-128.
struct Rev234<'a> {
    revision: u8,
    /// Bytes of the key of the file.
    key_length: usize,
    owner: PdfString<'a>,
    user: PdfString<'a>,
    flags: u32,
    id: &'a [u8],
    encrypts_metadata: bool,
}

impl<'a> Rev234<'a> {
    fn read(encryption: &Dict<'a>, revision: u8, flags: u32, id: &'a [u8]) -> Option<Self> {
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
            flags,
            id,
            encrypts_metadata: encryption.get(ENCRYPT_META_DATA).unwrap_or(true),
        })
    }

    /// Algorithm 7: the password of the owner decrypts the one of the user.
    fn owner_key(&self, password: &[u8]) -> Option<Vec<u8>> {
        let mut key = md5(&[&padded(password)]);
        if self.revision >= 3 {
            for _ in 0..50 {
                key = md5(&[&key]);
            }
        }
        // In revision 2 a key always has 5 bytes, whatever the file says.
        let length = if self.revision == 2 {
            5
        } else {
            self.key_length
        };
        let mut user_password = self.owner.to_vec();
        self.repeat_rc4(&key[..length], &mut user_password, true)?;
        self.user_key(&user_password)
    }

    /// Algorithms 2 and 6: the password of the user leads to the key of the file.
    fn user_key(&self, password: &[u8]) -> Option<Vec<u8>> {
        let password = padded(password);
        let flags = self.flags.to_le_bytes();
        let more: &[u8] = if self.revision >= 4 && !self.encrypts_metadata {
            &[0xFF; 4]
        } else {
            &[]
        };
        let mut key = md5(&[&password, &self.owner, &flags, self.id, more]);
        if self.revision >= 3 {
            for _ in 0..50 {
                key = md5(&[&key[..self.key_length]]);
            }
        }
        let key = &key[..self.key_length];
        let is_right = if self.revision == 2 {
            let mut check = PADDING;
            self.repeat_rc4(key, &mut check, false)?;
            *self.user == check
        } else {
            let mut check = md5(&[&PADDING, self.id]);
            self.repeat_rc4(key, &mut check, false)?;
            // Whatever comes after these 16 bytes has no meaning.
            self.user.starts_with(&check)
        };
        is_right.then(|| key.to_vec())
    }

    /// Applies RC4 once, or from revision 3 on 20 times with a different key each time.
    fn repeat_rc4(&self, key: &[u8], data: &mut [u8], is_backwards: bool) -> Option<()> {
        let rounds = if self.revision == 2 { 1 } else { 20 };
        for i in 0..rounds {
            let round = if is_backwards { rounds - 1 - i } else { i };
            let key: Vec<u8> = key.iter().map(|byte| byte ^ round).collect();
            rc4(&key, data).ok()?;
        }
        Some(())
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

/// The encryption with AES-256.
struct Rev56<'a> {
    revision: u8,
    owner: Check,
    user: Check,
    /// The key of the file, encrypted for the owner and for users.
    keys: [Option<PdfString<'a>>; 2],
}

/// `/O` or `/U`, by which a password is recognized.
struct Check([u8; 48]);

impl Check {
    fn read(encryption: &Dict<'_>, key: &[u8]) -> Option<Self> {
        let string = encryption.get::<PdfString<'_>>(key)?;
        // Some programs append zeros.
        Some(Self(*string.first_chunk()?))
    }

    fn hash(&self) -> &[u8] {
        &self.0[..32]
    }

    /// Makes the hash different in every file.
    fn salt(&self) -> &[u8] {
        &self.0[32..40]
    }

    /// Makes the key different that the key of the file is encrypted with.
    fn key_salt(&self) -> &[u8] {
        &self.0[40..]
    }
}

impl<'a> Rev56<'a> {
    fn read(encryption: &Dict<'a>, revision: u8) -> Option<Self> {
        (encryption.get::<u8>(V)? == 5).then_some(())?;
        Some(Self {
            revision,
            owner: Check::read(encryption, O)?,
            user: Check::read(encryption, U)?,
            keys: [encryption.get(OE), encryption.get(UE)],
        })
    }

    /// Algorithm 2.A for the owner.
    fn owner_key(&self, password: &[u8]) -> Option<[u8; 32]> {
        // The hashes for the owner depend on the entry for users.
        self.key(password, &self.owner, &self.user.0, self.keys[0].as_ref())
    }

    /// Algorithm 2.A for users.
    fn user_key(&self, password: &[u8]) -> Option<[u8; 32]> {
        self.key(password, &self.user, &[], self.keys[1].as_ref())
    }

    fn key(
        &self,
        password: &[u8],
        check: &Check,
        user: &[u8],
        encrypted: Option<&PdfString<'_>>,
    ) -> Option<[u8; 32]> {
        let hash = |salt| hash(password, salt, user, self.revision);
        if hash(check.salt()) != check.hash() {
            return None;
        }
        let encrypted: [u8; 32] = encrypted?[..].try_into().ok()?;
        Some(decrypt_key(&hash(check.key_salt()), encrypted))
    }
}

/// Algorithm 13: whether `key` is the one that the permissions are encrypted with.
fn is_proven(encryption: &Dict<'_>, key: &[u8; 32]) -> bool {
    let permissions = encryption.get::<PdfString<'_>>(PERMS);
    let first = permissions.and_then(|text| text.first_chunk().copied());
    first.is_some_and(|block| &decrypt_block(key, block)[9..12] == b"adb")
}

/// Returns the bytes of a password that count for AES-256.
fn password_56(password: &str) -> &[u8] {
    &password.as_bytes()[..password.len().min(LONGEST)]
}

/// Algorithm 2.B, and the plain hash that revision 5 had instead.
fn hash(password: &[u8], salt: &[u8], user: &[u8], revision: u8) -> [u8; 32] {
    let first = Sha256::new()
        .chain_update(password)
        .chain_update(salt)
        .chain_update(user)
        .finalize();
    if revision == 5 {
        return first.into();
    }
    let mut hash = first.to_vec();
    let mut round = 0;
    loop {
        let (key, vector) = hash[..2 * BLOCK].split_at(BLOCK);
        let mut data = [password, &hash, user].concat().repeat(64);
        let (key, vector) = (key.try_into(), vector.try_into());
        encrypt_blocks(key.expect("16"), vector.expect("16"), &mut data);
        // The remainder of a number with 16 digits to the base of 256, which itself leaves 1.
        let sum: u32 = data[..BLOCK].iter().copied().map(u32::from).sum();
        hash = match sum % 3 {
            0 => Sha256::digest(&data).to_vec(),
            1 => Sha384::digest(&data).to_vec(),
            _ => Sha512::digest(&data).to_vec(),
        };
        round += 1;
        let last = u32::from(*data.last().expect("there are 64 parts"));
        if round >= 64 && last <= round - 32 {
            let hash = hash.first_chunk();
            return *hash.expect("every hash has 32 bytes or more");
        }
    }
}
