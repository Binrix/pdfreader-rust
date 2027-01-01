//! Writes the objects of a PDF file.
//!
//! Everything that hayro has read is written anew from what it has understood, never copied as
//! it stands. So a damaged part cannot spread, and all strings and streams pass through one place.

use std::io::Write as _;

use hayro_syntax::object::String as PdfString;
use hayro_syntax::object::dict::keys::CONTENTS;
use hayro_syntax::object::{Dict, FromBytes, MaybeRef, Number, Object, ObjectIdentifier};

/// The entry that tells which bytes of the file a signature is for.
const BYTE_RANGE: &[u8] = b"ByteRange";

/// Number and generation of an object in the new file.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Reference {
    pub number: u32,
    pub generation: u16,
}

impl Reference {
    /// Creates a reference to an object that has never been replaced by another one.
    pub fn first(number: u32) -> Self {
        Self {
            number,
            generation: 0,
        }
    }

    /// Returns the reference to `id`, or `None` if no valid file can have such an object.
    pub fn to(id: ObjectIdentifier) -> Option<Self> {
        Some(Self {
            number: id.obj_number,
            generation: u16::try_from(id.gen_number).ok()?,
        })
    }
}

/// Tells where the objects of the opened file are in the new one.
pub trait References {
    /// Returns the new place of `id`, or `None` if the new file goes without that object.
    fn find(&mut self, id: ObjectIdentifier) -> Option<Reference>;

    /// Returns whether the strings of the object are encrypted afterwards.
    fn is_encrypted(&self) -> bool;
}

/// For objects that keep their numbers.
#[derive(Default)]
pub struct Unchanged {
    pub is_encrypted: bool,
}

impl References for Unchanged {
    fn find(&mut self, id: ObjectIdentifier) -> Option<Reference> {
        Reference::to(id)
    }

    fn is_encrypted(&self) -> bool {
        self.is_encrypted
    }
}

/// Returns whether `byte` can be a part of a name, a number or a keyword.
fn is_regular(byte: u8) -> bool {
    !crate::is_pdf_whitespace(byte) && !b"()<>[]{}/%".contains(&byte)
}

/// Writes something that only needs a space before it if it would run into what is there.
fn token(out: &mut Vec<u8>, text: &[u8]) {
    if out.last().copied().is_some_and(is_regular) && text.first().copied().is_some_and(is_regular)
    {
        out.push(b' ');
    }
    out.extend(text);
}

pub fn name(out: &mut Vec<u8>, name: &[u8]) {
    out.push(b'/');
    for &byte in name {
        if byte.is_ascii_graphic() && is_regular(byte) && byte != b'#' {
            out.push(byte);
        } else {
            write!(out, "#{byte:02X}").expect("memory takes everything");
        }
    }
}

pub fn string(out: &mut Vec<u8>, text: &[u8]) {
    out.push(b'(');
    for &byte in text {
        match byte {
            b'(' | b')' | b'\\' => out.extend([b'\\', byte]),
            // Readers take a line break of any kind for `\n`.
            b'\r' => out.extend(b"\\r"),
            b'\n' => out.extend(b"\\n"),
            _ => out.push(byte),
        }
    }
    out.push(b')');
}

/// Reads what [`string`] has written at the start of `text`, and returns it with the rest.
pub fn read_string(text: &[u8]) -> (Vec<u8>, &[u8]) {
    let mut string = Vec::new();
    let mut bytes = text.iter();
    bytes.next();
    let mut next = || *bytes.next().expect("every string has an end");
    loop {
        string.push(match next() {
            b')' => break,
            b'\\' => match next() {
                b'r' => b'\r',
                b'n' => b'\n',
                byte => byte,
            },
            byte => byte,
        });
    }
    (string, bytes.as_slice())
}

/// Writes a string that is never encrypted.
fn open_string(out: &mut Vec<u8>, text: &[u8]) {
    out.push(b'<');
    for byte in text {
        write!(out, "{byte:02X}").expect("memory takes everything");
    }
    out.push(b'>');
}

pub fn integer(out: &mut Vec<u8>, number: impl Into<i64>) {
    token(out, number.into().to_string().as_bytes());
}

/// Writes a number of our own, to a thousandth of a point.
pub fn decimal(out: &mut Vec<u8>, number: f64) {
    let text = format!("{number:.3}");
    let text = text.trim_end_matches('0').trim_end_matches('.');
    token(out, if text == "-0" { b"0" } else { text.as_bytes() });
}

fn number(out: &mut Vec<u8>, number: Number) {
    let (whole, exact) = (number.as_i64(), number.as_f64());
    if whole as f64 == exact {
        integer(out, whole);
    } else if exact.is_finite() {
        // The shortest form that reads as the same number, and never with an exponent.
        token(out, exact.to_string().as_bytes());
    } else {
        integer(out, 0);
    }
}

/// Writes a value that is there already.
pub fn written(out: &mut Vec<u8>, value: &[u8]) {
    token(out, value);
}

pub fn reference(out: &mut Vec<u8>, reference: Reference) {
    let Reference { number, generation } = reference;
    token(out, format!("{number} {generation} R").as_bytes());
}

pub fn value(out: &mut Vec<u8>, value: &MaybeRef<Object<'_>>, references: &mut impl References) {
    match value {
        MaybeRef::Ref(id) => match references.find((*id).into()) {
            Some(found) => reference(out, found),
            None => token(out, b"null"),
        },
        MaybeRef::NotRef(object) => self::object(out, object, references),
    }
}

/// Writes any object but a stream, which needs [`stream`].
pub fn object(out: &mut Vec<u8>, object: &Object<'_>, references: &mut impl References) {
    match object {
        Object::Boolean(value) => token(out, value.to_string().as_bytes()),
        Object::Number(value) => number(out, *value),
        Object::String(value) => string(out, value.as_bytes()),
        Object::Name(value) => name(out, value.as_ref()),
        Object::Dict(value) => {
            out.extend(b"<<");
            entries(out, value, &[], references);
            out.extend(b">>");
        }
        Object::Array(value) => {
            out.push(b'[');
            for item in value.raw_iter() {
                self::value(out, &item, references);
            }
            out.push(b']');
        }
        // A stream is never inside another object.
        Object::Null(_) | Object::Stream(_) => token(out, b"null"),
    }
}

/// Writes the entries of `dict` without those in `except`.
pub fn entries(
    out: &mut Vec<u8>,
    dict: &Dict<'_>,
    except: &[&[u8]],
    references: &mut impl References,
) {
    for (key, value) in dict.entries() {
        if except.contains(&key.as_ref()) {
            continue;
        }
        name(out, key.as_ref());
        if *key == *CONTENTS
            && references.is_encrypted()
            && let Some(signature) = signature(dict)
        {
            open_string(out, &signature);
        } else {
            self::value(out, &value, references);
        }
    }
}

/// Returns the signature in `dict` as it is in the file, if there is one.
///
/// It is the only string of an object that is not encrypted, because it is calculated from the
/// encrypted file. hayro decrypts it all the same.
fn signature<'a>(dict: &Dict<'a>) -> Option<PdfString<'a>> {
    dict.contains_key(BYTE_RANGE).then_some(())?;
    Dict::from_bytes(dict.data())?.get(CONTENTS)
}

/// Writes a stream with `entries` in its dictionary, which go without the length.
pub fn stream(out: &mut Vec<u8>, entries: &[u8], data: &[u8]) {
    out.extend(b"<<");
    out.extend(entries);
    out.extend(b"/Length");
    token(out, data.len().to_string().as_bytes());
    out.extend(b">>\nstream\n");
    out.extend(data);
    out.extend(b"\nendstream");
}

/// Writes `body` as an object of its own that others can refer to.
pub fn indirect(out: &mut Vec<u8>, reference: Reference, body: impl FnOnce(&mut Vec<u8>)) {
    let Reference { number, generation } = reference;
    out.extend(format!("{number} {generation} obj\n").as_bytes());
    body(out);
    out.extend(b"\nendobj\n");
}

#[cfg(test)]
mod tests {
    use hayro_syntax::object::FromBytes;

    use super::*;

    /// Reads `source` with hayro and writes it again.
    fn again(source: &str) -> String {
        let mut out = Vec::new();
        let read = Object::from_bytes(source.as_bytes()).unwrap();
        object(&mut out, &read, &mut Unchanged::default());
        String::from_utf8(out).unwrap()
    }

    #[test]
    fn objects_stay_the_same() {
        for (source, written) in [
            ("null", "null"),
            ("true", "true"),
            ("[ true false null ]", "[true false null]"),
            ("[1 -2 +3 0.5 -.25 4. 1.0]", "[1 -2 3 0.5 -0.25 4 1]"),
            ("[/A /B (c) /D 1 2 0 R 3 4]", "[/A/B(c)/D 1 2 0 R 3 4]"),
            ("<< /B 1 /A << /C [2 0 R] >> >>", "<</A<</C[2 0 R]>>/B 1>>"),
            ("<48 69>", "(Hi)"),
        ] {
            assert_eq!(again(source), written);
            assert_eq!(again(written), written);
        }
    }

    #[test]
    fn numbers_keep_their_value() {
        for number in ["0.1", "123456.789", "0.0000000123", "9007199254740993"] {
            assert_eq!(again(number), number);
        }
        // Too many digits for hayro, which takes it for infinite.
        assert_eq!(again(&"9".repeat(400)), "0");
    }

    #[test]
    fn names_and_strings_may_contain_anything() {
        let all: Vec<u8> = (0..=255).collect();
        let mut out = Vec::new();
        string(&mut out, &all);
        let Some(Object::String(read)) = Object::from_bytes(&out) else {
            panic!("no string");
        };
        assert_eq!(read.as_bytes(), all);
        out.extend(b"/Next(one)");
        assert_eq!(read_string(&out), (all.clone(), &b"/Next(one)"[..]));

        let mut out = Vec::new();
        name(&mut out, &all);
        let Some(Object::Name(read)) = Object::from_bytes(&out) else {
            panic!("no name");
        };
        assert_eq!(read.as_ref(), all);
    }

    #[test]
    fn numbers_of_our_own_are_short() {
        let mut out = Vec::new();
        for number in [1.0, 0.5, -0.0001, 595.2756, -10.0] {
            decimal(&mut out, number);
        }
        assert_eq!(out, b"1 0.5 0 595.276 -10");
    }

    #[test]
    fn missing_objects_become_null() {
        struct Nothing;
        impl References for Nothing {
            fn find(&mut self, _: ObjectIdentifier) -> Option<Reference> {
                None
            }

            fn is_encrypted(&self) -> bool {
                false
            }
        }
        let read = Object::from_bytes(b"[1 0 R 2]").unwrap();
        let mut out = Vec::new();
        object(&mut out, &read, &mut Nothing);
        assert_eq!(out, b"[null 2]");
    }
}
