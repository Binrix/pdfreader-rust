//! Finds the keys of files that other programs have encrypted.

use std::sync::Arc;

use blatt_crypt::{Cipher, Encryption, Error, Key};
use blatt_testkit::{locked, pdf};
use hayro_syntax::Pdf;

/// Opens a file with a `password` that is right, and unlocks its encryption with another one.
fn unlock(data: &[u8], password: &str, other: &str) -> Result<Key, Error> {
    let shared: Arc<[u8]> = data.into();
    let pdf = Pdf::new_with_password(Arc::new(Arc::clone(&shared)), password).unwrap();
    let encryption = Encryption::find(&shared, pdf.xref()).expect("it is encrypted");
    encryption.unlock(other)
}

/// Replaces the only `from` in a file. Both have to be as long, so that nothing moves.
fn replace(data: &[u8], from: &str, to: &str) -> Vec<u8> {
    assert_eq!(from.len(), to.len());
    let mut places = data.windows(from.len());
    let at = places.position(|w| w == from.as_bytes()).expect(from);
    [&data[..at], to.as_bytes(), &data[at + from.len()..]].concat()
}

#[test]
fn both_passwords_lead_to_the_same_key() {
    let ciphers = [
        Cipher::Rc4,
        Cipher::Rc4,
        Cipher::Aes128,
        Cipher::Aes256,
        Cipher::Aes256,
    ];
    for ((name, data), cipher) in locked::FILES.into_iter().zip(ciphers) {
        let key = unlock(data, locked::USER, locked::USER).expect(name);
        assert_eq!((key.strings(), key.streams()), (cipher, cipher), "{name}");
        assert_eq!(unlock(data, locked::USER, locked::OWNER), Ok(key), "{name}");
        for wrong in ["", "Not this one", "schlüssel", "Ω"] {
            let refused = unlock(data, locked::USER, wrong);
            assert_eq!(refused, Err(Error::WrongKey), "{name}");
        }
    }
    for (name, data) in locked::SAME {
        unlock(data, locked::USER, locked::USER).expect(name);
    }
}

#[test]
fn a_key_has_to_fit_what_the_file_has_to_check_it() {
    // The password is still right, but `/OE` and `/UE` lead to another key.
    for name in ["AES, 256 bits, old", "AES, 256 bits"] {
        let (_, data) = locked::FILES.into_iter().find(|(n, _)| *n == name).unwrap();
        for (entry, password) in [("/OE <", locked::OWNER), ("/UE <", locked::USER)] {
            let at = data.windows(5).position(|w| w == entry.as_bytes()).unwrap();
            let mut damaged = data.to_vec();
            let digit = &mut damaged[at + 5];
            *digit = if *digit == b'0' { b'1' } else { b'0' };
            let refused = unlock(&damaged, password, password);
            assert_eq!(refused, Err(Error::WrongKey), "{name}");
        }
        // Without anything to check it, nobody knows.
        let damaged = replace(data, "/Perms", "/Terms");
        let refused = unlock(&damaged, locked::USER, locked::USER);
        assert_eq!(refused, Err(Error::WrongKey), "{name}");
    }
    let empty = pdf::protected(-4, [("", "")]);
    assert_eq!(unlock(&empty, "", ""), Err(Error::WrongKey));
}

#[test]
fn what_is_not_known_for_certain_is_refused() {
    let (_, data) = locked::FILES[2];
    let unlock = |data: &[u8]| unlock(data, locked::USER, locked::USER);
    // hayro takes these for not encrypted, and what it reads is not what the file says.
    for (from, to) in [
        ("/CFM /AESV2", "/CFM /None "),
        ("/CFM /AESV2", "/CMF /AESV2"),
        ("/StmF /StdCF", "/StmF /Other"),
        ("/StrF /StdCF", "/StrF /Other"),
    ] {
        assert_eq!(
            unlock(&replace(data, from, to)),
            Err(Error::Unknown),
            "{to}"
        );
    }
    // What the file really wants to be readable is something else.
    let plain = unlock(&replace(data, "/StmF /StdCF", "/Stmf /StdCF")).unwrap();
    assert_eq!(plain.streams(), Cipher::None);
    assert_eq!(plain.strings(), Cipher::Aes128);
}

#[test]
fn a_key_and_its_errors_tell_nothing() {
    let (_, data) = locked::FILES[4];
    let key = unlock(data, locked::USER, locked::USER).unwrap();
    assert_eq!(
        format!("{key:?}"),
        "Key { strings: Aes256, streams: Aes256, .. }"
    );
    let refused = unlock(data, locked::USER, "Not this one").unwrap_err();
    assert!(!format!("{refused} {refused:?}").contains("Not this one"));
}
