//! The ciphers that a PDF file can be encrypted with, all of them from libraries.

use aes::cipher::block_padding::{NoPadding, Pkcs7};
use aes::cipher::{BlockCipherDecrypt, BlockCipherEncrypt, BlockModeDecrypt, BlockModeEncrypt};
use aes::cipher::{KeyInit, KeyIvInit};
use aes::{Aes128, Aes256};
use md5::{Digest, Md5};
use rc4::{Rc4, StreamCipher};

use crate::Error;

/// Bytes of a block of AES, and of the random vector in front of what it has encrypted.
pub const BLOCK: usize = 16;

/// What a string or stream is encrypted with.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Cipher {
    /// Nothing, which the standard calls `Identity`.
    None,
    Rc4,
    Aes128,
    Aes256,
}

impl Cipher {
    /// Encrypts `data` with `key`, which has to be one for this cipher.
    pub fn encrypt(self, key: &[u8], data: &[u8]) -> Result<Vec<u8>, Error> {
        match self {
            Self::None => Ok(data.to_vec()),
            Self::Rc4 => {
                let mut data = data.to_vec();
                rc4(key, &mut data)?;
                Ok(data)
            }
            Self::Aes128 => encrypt_cbc::<Aes128>(key, data),
            Self::Aes256 => encrypt_cbc::<Aes256>(key, data),
        }
    }
}

/// Encrypts `data` with a new random vector, which comes first in the result.
fn encrypt_cbc<C: BlockCipherEncrypt + KeyInit>(key: &[u8], data: &[u8]) -> Result<Vec<u8>, Error>
where
    cbc::Encryptor<C>: KeyIvInit + BlockModeEncrypt,
{
    // The last block is always filled up, with a whole one if there is nothing to fill.
    let length = (data.len() / BLOCK + 1) * BLOCK;
    let mut out = Vec::with_capacity(BLOCK + length);
    out.extend(random::<BLOCK>()?);
    out.extend(data);
    out.resize(BLOCK + length, 0);
    let (vector, blocks) = out.split_at_mut(BLOCK);
    cbc::Encryptor::<C>::new_from_slices(key, vector)
        .map_err(|_| Error::Unknown)?
        .encrypt_padded::<Pkcs7>(blocks, data.len())
        .expect("there is room for the last block");
    Ok(out)
}

/// Returns random numbers of the system.
///
/// # Errors
///
/// Returns [`Error::NoRandomNumbers`] if it has none.
pub fn random<const N: usize>() -> Result<[u8; N], Error> {
    let mut numbers = [0; N];
    getrandom::fill(&mut numbers).map_err(|_| Error::NoRandomNumbers)?;
    Ok(numbers)
}

/// Encrypts whole blocks with AES-128, without anything random in front. Only for hashes.
pub fn encrypt_blocks(key: &[u8; BLOCK], vector: &[u8; BLOCK], blocks: &mut [u8]) {
    let length = blocks.len();
    cbc::Encryptor::<Aes128>::new(key.into(), vector.into())
        .encrypt_padded::<NoPadding>(blocks, length)
        .expect("these are whole blocks");
}

/// Decrypts the key of a file, which is encrypted with AES-256 and a vector of zeros.
pub fn decrypt_key(key: &[u8; 32], mut data: [u8; 32]) -> [u8; 32] {
    cbc::Decryptor::<Aes256>::new(key.into(), &[0; BLOCK].into())
        .decrypt_padded::<NoPadding>(&mut data)
        .expect("these are whole blocks");
    data
}

/// Decrypts a single block with AES-256.
pub fn decrypt_block(key: &[u8; 32], data: [u8; BLOCK]) -> [u8; BLOCK] {
    let mut block = data.into();
    Aes256::new(key.into()).decrypt_block(&mut block);
    block.into()
}

/// Encrypts `data` with RC4, or decrypts it, which is the same. Fails for an empty key.
pub fn rc4(key: &[u8], data: &mut [u8]) -> Result<(), Error> {
    let mut cipher = Rc4::new_from_slice(key).map_err(|_| Error::Unknown)?;
    cipher.apply_keystream(data);
    Ok(())
}

/// Returns the MD5 of all `parts`, one after the other.
pub fn md5(parts: &[&[u8]]) -> [u8; 16] {
    let mut hash = Md5::new();
    parts.iter().for_each(|part| hash.update(part));
    hash.finalize().into()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bytes(hex: &str) -> Vec<u8> {
        let digits = hex.as_bytes().as_chunks::<2>().0;
        let byte = |pair| u8::from_str_radix(std::str::from_utf8(pair).unwrap(), 16).unwrap();
        digits.iter().map(|pair| byte(pair)).collect()
    }

    // The examples of the standards, to see that each library is the right one and gets its
    // parameters in the right order.

    #[test]
    fn md5_and_rc4_give_the_well_known_bytes() {
        let hash = "900150983cd24fb0d6963f7d28e17f72";
        assert_eq!(md5(&[b"abc"])[..], bytes(hash));
        assert_eq!(md5(&[b"a", b"", b"bc"])[..], bytes(hash));

        for (key, text, encrypted) in [
            ("Key", "Plaintext", "bbf316e8d940af0ad3"),
            ("Wiki", "pedia", "1021bf0420"),
        ] {
            let mut data = text.as_bytes().to_vec();
            rc4(key.as_bytes(), &mut data).unwrap();
            assert_eq!(data, bytes(encrypted));
        }
        // It must never go unnoticed that nothing has been encrypted.
        assert_eq!(rc4(b"", &mut [1, 2]), Err(Error::Unknown));
    }

    #[test]
    fn aes_gives_the_bytes_of_its_standard() {
        // SP 800-38A, F.2.1 and F.2.6, whose vector is not zero but only changes the result.
        let key = bytes("2b7e151628aed2a6abf7158809cf4f3c")
            .try_into()
            .unwrap();
        let vector: [u8; 16] = bytes("000102030405060708090a0b0c0d0e0f")
            .try_into()
            .unwrap();
        let text = bytes("6bc1bee22e409f96e93d7e117393172aae2d8a571e03ac9c9eb76fac45af8e51");
        let mut data = text.clone();
        encrypt_blocks(&key, &vector, &mut data);
        let encrypted = "7649abac8119b246cee98e9b12e9197d5086cb9b507219ee95db113a917678b2";
        assert_eq!(data, bytes(encrypted));

        let key = "603deb1015ca71be2b73aef0857d77811f352c073b6108d72d9810a30914dff4";
        let key = bytes(key).try_into().unwrap();
        let encrypted = "f58c4c04d6e5f1ba779eabfb5f7bfbd69cfc4e967edb808d679f777bc6702c7d";
        let mut data = decrypt_key(&key, bytes(encrypted).try_into().unwrap());
        data.iter_mut().zip(vector).for_each(|(a, b)| *a ^= b);
        assert_eq!(data[..], text);

        // F.1.6: a single block without a vector.
        let encrypted = bytes("f3eed1bdb5d2a03c064b5a7e3db181f8")
            .try_into()
            .unwrap();
        assert_eq!(decrypt_block(&key, encrypted)[..], text[..16]);
    }

    #[test]
    fn the_last_block_is_always_filled_up() {
        for cipher in [Cipher::Aes128, Cipher::Aes256] {
            let key = &[7; 32][..if cipher == Cipher::Aes128 { 16 } else { 32 }];
            for (length, blocks) in [(0, 1), (15, 1), (16, 2), (17, 2), (1000, 63)] {
                let encrypted = cipher.encrypt(key, &vec![0; length]).unwrap();
                assert_eq!(encrypted.len(), (1 + blocks) * BLOCK, "{length}");
            }
            // A key for the other one.
            assert_eq!(cipher.encrypt(&[7; 5], b"text"), Err(Error::Unknown));
        }
    }

    #[test]
    fn the_same_text_never_looks_the_same() {
        let encrypt = |_| Cipher::Aes256.encrypt(&[7; 32], b"text").unwrap();
        let mut all: Vec<_> = (0..1000).map(encrypt).collect();
        all.sort_unstable();
        all.dedup();
        assert_eq!(all.len(), 1000);
    }
}
