//! Changes encrypted files in both ways. hayro reads the results with both passwords, and here
//! they are also looked at the way somebody without a password sees them.

use std::collections::HashSet;
use std::sync::Arc;

use blatt_crypt::Encryption;
use blatt_pdf::{
    Annotation, Changes, Edit, EditError, Markup, MarkupKind, Note, Original, Page, PdfFile, Quad,
    Revised,
};
use blatt_testkit::{locked, pdf};
use blatt_text::TextDocument;
use hayro_syntax::Pdf;
use hayro_syntax::object::dict::keys::CONTENTS;
use hayro_syntax::object::{
    Array, Dict, FromBytes, MaybeRef, Name, Object, Stream, String as PdfString,
};

type File = Arc<[u8]>;

const ADDRESS: &str = "https://example.org/";
/// A part of what draws the highlight, and the text of the first page.
const DRAWING: &str = " rg";
const TEXT: &str = "Tj ET";

fn locked(data: &[u8], password: &str) -> PdfFile {
    PdfFile::new(data).with_password(password)
}

/// Turns the first page, marks something on it and reverses the order of the pages.
fn changes(pages: usize) -> Changes {
    let mut changes = Changes::none(pages);
    changes.pages[0].quarter_turns = 1;
    changes.pages[0].annotations = vec![Annotation::Markup(Markup::new(
        MarkupKind::Highlight,
        [Quad::upright(10.0, 10.0, 50.0, 20.0)],
        [255, 230, 51],
    ))];
    changes.pages.reverse();
    changes
}

/// Changes a file in both ways, and checks the results.
fn both(file: &PdfFile) -> [File; 2] {
    let original = Original::open(file).expect("it can be changed");
    let changes = changes(original.page_count());
    let appended = original.append(&changes).unwrap();
    original.check(&changes, &appended).unwrap();
    [appended, original.rewrite(&changes).unwrap()]
}

fn open(file: &[u8], password: &str) -> Pdf {
    let file: File = file.into();
    Pdf::new_with_password(Arc::new(file), password).expect("the password is right")
}

/// Returns all strings and the unpacked data of all streams that are in use, as they are with a
/// password.
fn texts(pdf: &Pdf) -> Vec<Vec<u8>> {
    fn add(texts: &mut Vec<Vec<u8>>, object: Object<'_>) {
        let mut add_value = |value: MaybeRef<Object<'_>>| {
            if let MaybeRef::NotRef(object) = value {
                add(texts, object);
            }
        };
        match object {
            Object::Dict(dict) => dict.entries().for_each(|(_, value)| add_value(value)),
            Object::Array(array) => array.raw_iter().for_each(add_value),
            Object::Stream(stream) => {
                stream
                    .dict()
                    .entries()
                    .for_each(|(_, value)| add_value(value));
                texts.push(stream.decoded().unwrap_or_default().into_owned());
            }
            Object::String(string) => texts.push(string.to_vec()),
            _ => {}
        }
    }
    let mut texts = Vec::new();
    pdf.objects()
        .into_iter()
        .for_each(|object| add(&mut texts, object));
    texts
}

fn contains(texts: &[Vec<u8>], text: &str) -> bool {
    let is_in = |t: &Vec<u8>| t.windows(text.len()).any(|w| w == text.as_bytes());
    texts.iter().any(is_in)
}

/// Returns everything in the new part of a file, from `start` on, that somebody can read without
/// a password: the bytes themselves, hexadecimal strings, and streams that can be unpacked.
fn readable(file: &File, start: usize, password: &str) -> Vec<Vec<u8>> {
    let mut texts = vec![file[start..].to_vec()];
    for (at, _) in file.iter().enumerate().filter(|(_, byte)| **byte == b'<') {
        texts.extend(PdfString::from_bytes(&file[at..]).map(|string| string.to_vec()));
    }
    for raw in raw_objects(file, start, password) {
        if let Object::Stream(stream) = raw {
            texts.push(stream.decoded().unwrap_or_default().into_owned());
        }
    }
    texts
}

/// Returns the objects from `start` on as they are in the file, with all of their strings and
/// data encrypted. Those that are packed together are not among them.
fn raw_objects<'a>(file: &'a File, start: usize, password: &str) -> Vec<Object<'a>> {
    let pdf = open(file, password);
    let mut objects = Vec::new();
    for object in pdf.objects() {
        let dict = match &object {
            Object::Dict(dict) => dict,
            Object::Stream(stream) => stream.dict(),
            _ => continue,
        };
        let Some(at) = position(file, dict.data()).filter(|at| *at >= start) else {
            continue;
        };
        let raw = match object {
            Object::Stream(_) => Stream::from_bytes(&file[at..]).map(Object::Stream),
            _ => Dict::from_bytes(&file[at..]).map(Object::Dict),
        };
        objects.push(raw.unwrap());
    }
    objects
}

/// Returns where `part` is in `file`, or `None` if it is in a stream of packed objects.
fn position(file: &File, part: &[u8]) -> Option<usize> {
    // The parser has a copy of the pointer to the file, and not of its bytes.
    let places = file.windows(part.len()).enumerate();
    let mut places = places.filter(|(_, bytes)| *bytes == part);
    places.next_back().map(|(at, _)| at)
}

/// Returns what a file says about its encryption, without the way it is written there.
fn encryption(file: &File, password: &str) -> String {
    let pdf = open(file, password);
    let encryption = Encryption::find(file, pdf.xref()).expect("it is still encrypted");
    format!(
        "{:?} {:?} {:?}",
        encryption.dict(),
        encryption.id(),
        encryption.unlock(password).unwrap()
    )
}

#[test]
fn new_versions_open_with_both_passwords_and_say_the_same() {
    let files = locked::FILES
        .into_iter()
        .chain([("AES, short key", locked::SHORT_KEY)]);
    for (name, data) in files {
        for changed_with in [locked::USER, locked::OWNER] {
            let source = locked(data, changed_with);
            let before = texts(&open(data, changed_with));
            assert!(contains(&before, ADDRESS) && contains(&before, TEXT));
            for new in both(&source) {
                for password in [locked::USER, locked::OWNER] {
                    let pdf = open(&new, password);
                    assert_eq!(pdf.pages().len(), 2, "{name}");
                    let after = texts(&pdf);
                    for text in [ADDRESS, TEXT, DRAWING, "Zur zweiten T"] {
                        assert!(contains(&after, text), "{name}: {text}");
                    }
                    let old: File = data.into();
                    assert_eq!(encryption(&new, password), encryption(&old, password));
                }
                let nobody: File = Arc::clone(&new);
                for wrong in ["", "Not this one"] {
                    let result = Pdf::new_with_password(Arc::new(Arc::clone(&nobody)), wrong);
                    assert!(result.is_err(), "{name}");
                }
            }
        }
    }
}

#[test]
fn the_catalog_can_be_found_before_anything_is_unpacked() {
    // Windows opens no files with RC4 and a password otherwise.
    for (name, data) in locked::FILES {
        let [_, rewritten] = both(&locked(data, locked::USER));
        assert!(contains(&[rewritten.to_vec()], "/ObjStm"), "{name}");
        let is_catalog = |object: Object<'_>| match object {
            Object::Dict(dict) => dict.get::<Name<'_>>(b"Type").as_deref() == Some(b"Catalog"),
            _ => false,
        };
        let mut objects = raw_objects(&rewritten, 0, locked::USER).into_iter();
        assert!(objects.any(is_catalog), "{name}");
    }
}

#[test]
fn a_new_version_can_be_changed_like_any_other() {
    // The rewritten ones have packed objects, whose strings are not encrypted one by one.
    for (name, data) in locked::FILES {
        let [appended, rewritten] = both(&locked(data, locked::USER));
        for first in [appended, rewritten] {
            for second in both(&locked(&first, locked::OWNER)) {
                let pdf = open(&second, locked::USER);
                let after = texts(&pdf);
                assert!(
                    contains(&after, ADDRESS) && contains(&after, TEXT),
                    "{name}"
                );
                let start = if second.starts_with(&first) {
                    first.len()
                } else {
                    0
                };
                let open = readable(&second, start, locked::USER);
                assert!(!contains(&open, ADDRESS), "{name}");
            }
        }
    }
}

#[test]
fn files_that_open_without_a_password_keep_the_one_of_the_owner() {
    for (name, data) in locked::OPEN {
        let [appended, rewritten] = both(&PdfFile::new(data));
        for (new, start) in [(appended, data.len()), (rewritten, 0)] {
            for password in ["", locked::OWNER] {
                let after = texts(&open(&new, password));
                assert!(
                    contains(&after, ADDRESS) && contains(&after, TEXT),
                    "{name}"
                );
            }
            let pdf = open(&new, "");
            let encryption = Encryption::find(&new, pdf.xref()).unwrap();
            assert!(encryption.is_owner_password(locked::OWNER), "{name}");
            assert!(!encryption.is_owner_password("Not this one"), "{name}");
            assert!(!contains(&readable(&new, start, ""), DRAWING), "{name}");
        }
    }
}

#[test]
fn nothing_new_can_be_read_without_a_password() {
    let all = [ADDRESS, TEXT, DRAWING, "Zur zweiten T", "/Annot"];
    for (name, data) in locked::FILES.into_iter().chain(locked::SAME) {
        let source = locked(data, locked::USER);
        let [appended, rewritten] = both(&source);
        for (new, start) in [(appended, data.len()), (rewritten, 0)] {
            let readable = readable(&new, start, locked::USER);
            // Names are never encrypted, unless their object is packed.
            let is_packed = start == 0;
            for text in &all[..if is_packed { 5 } else { 4 }] {
                assert!(!contains(&readable, text), "{name}: {text}");
            }
        }
    }
    // The same search finds all of it in a file that is not encrypted.
    let page = (
        "/Annots [<< /Type /Annot /A << /URI (https://example.org/) >> >>]",
        TEXT,
    );
    let [_, open] = both(&PdfFile::new(pdf::document([page])));
    let readable = readable(&open, 0, "");
    for text in [ADDRESS, TEXT, DRAWING, "/Annot"] {
        assert!(contains(&readable, text), "{text}");
    }
}

#[test]
fn no_random_number_is_used_twice() {
    const RUNS: usize = 20;
    for (name, data) in locked::FILES {
        if !name.starts_with("AES") {
            continue;
        }
        let source = locked(data, locked::USER);
        let mut vectors = HashSet::new();
        let mut count = 0;
        let mut add = |encrypted: &[u8]| {
            count += 1;
            assert!(
                encrypted.len() >= 32 && encrypted.len().is_multiple_of(16),
                "{name}"
            );
            assert!(vectors.insert(encrypted[..16].to_vec()), "{name}");
        };
        let mut ids = HashSet::new();
        for _ in 0..RUNS {
            let [appended, rewritten] = both(&source);
            for (new, start) in [(appended, data.len()), (rewritten, 0)] {
                for object in raw_objects(&new, start, locked::USER) {
                    match object {
                        Object::Dict(dict) if dict.contains_key(b"Annots") => {
                            // The address of the link is the only string of the page.
                            let links = dict.get::<Array<'_>>(b"Annots").unwrap();
                            let link = links.iter::<Dict<'_>>().find_map(|link| {
                                link.get::<Dict<'_>>(b"A")?.get::<PdfString<'_>>(b"URI")
                            });
                            add(&link.unwrap());
                        }
                        Object::Stream(stream) => {
                            let kind = stream.dict().get::<Name<'_>>(b"Type");
                            if kind.as_deref() != Some(b"XRef") {
                                add(&stream.raw_data());
                            }
                        }
                        _ => {}
                    }
                }
                let id = new.windows(4).rposition(|w| w == b"/ID[").unwrap();
                let id = Array::from_bytes(&new[id + 3..]).unwrap();
                let id = id.iter::<PdfString<'_>>().nth(1).unwrap();
                assert!(ids.insert(id.to_vec()), "{name}");
            }
        }
        // Appended: the highlight and the address. Rewritten: that, two pages and the rest.
        assert!(count >= RUNS * 6, "{name}: {count}");
    }
}

#[test]
fn the_wrong_key_changes_nothing() {
    for (name, data) in locked::FILES {
        for wrong in ["", "Not this one"] {
            let refused = Original::open(&locked(data, wrong)).unwrap_err();
            assert_eq!(refused, EditError::WrongKey, "{name}");
            assert!(!format!("{refused} {refused:?}").contains("Not this one"));
        }
    }
    // hayro opens this one, but there is nothing in it to check the key.
    let page = [("/MediaBox [0 0 100 100]", "0 0 9 9 re f")];
    let unproven = PdfFile::new(pdf::protected(-1, page));
    assert_eq!(Original::open(&unproven).unwrap_err(), EditError::WrongKey);
}

#[test]
fn unknown_ciphers_change_nothing() {
    let (_, data) = locked::FILES[2];
    let text = String::from_utf8_lossy(data);
    assert_eq!(text.matches("/StmF /StdCF").count(), 1);
    for (from, to) in [
        ("/StmF /StdCF", "/StmF /Other"),
        ("/StrF /StdCF", "/StrF /Other"),
        ("/CFM /AESV2", "/CFM /None "),
    ] {
        let at = data.windows(from.len()).position(|w| w == from.as_bytes());
        let mut changed = data.to_vec();
        changed[at.unwrap()..][..to.len()].copy_from_slice(to.as_bytes());
        // hayro opens it, but takes what it cannot decrypt for readable.
        let refused = Original::open(&locked(&changed, locked::USER)).unwrap_err();
        assert_eq!(refused, EditError::Encrypted, "{to}");
    }
}

#[test]
fn a_file_with_less_protection_is_not_saved() {
    let source = locked(locked::FILES[4].1, locked::USER);
    let original = Original::open(&source).unwrap();
    let none = Changes::none(2);
    let same = original.append(&none).unwrap();
    assert_eq!(same, *source.data());
    assert_eq!(original.check(&none, &same), Ok(()));

    let page = |height| (format!("/MediaBox [0 0 100 {height}]"), "");
    let open = pdf::document([page(100), page(110)]);
    assert_eq!(original.check(&none, &open), Err(EditError::Encrypted));
    // The same passwords, but not the same key.
    let other: File = locked::FILES[3].1.into();
    assert_eq!(original.check(&none, &other), Err(EditError::Encrypted));
    let other: File = locked::OPEN[1].1.into();
    assert_eq!(original.check(&none, &other), Err(EditError::Encrypted));
}

#[test]
fn a_damaged_file_is_repaired_and_stays_encrypted() {
    for (name, data) in locked::FILES {
        // Only the way to the cross-references is right, not their entries.
        let first = b"0000000009 00000 n";
        let at = data.windows(first.len()).position(|w| w == first).unwrap();
        let mut damaged = data.to_vec();
        damaged[at + 9] = b'5';
        let original = Original::open(&locked(&damaged, locked::USER)).expect(name);
        assert!(original.is_damaged(), "{name}");
        let changes = changes(2);
        assert_eq!(original.append(&changes), Err(EditError::Damaged));
        let new = original.rewrite(&changes).expect(name);
        let after = texts(&open(&new, locked::OWNER));
        assert!(
            contains(&after, ADDRESS) && contains(&after, TEXT),
            "{name}"
        );
        assert!(!contains(&readable(&new, 0, locked::USER), ADDRESS));

        // Without that way, the `/ID` is not known, and it is a part of the older keys.
        let end = data.windows(9).rposition(|w| w == b"startxref").unwrap();
        let lost = Original::open(&locked(&data[..end], locked::USER));
        if name.starts_with("AES, 256") {
            let new = lost.unwrap().rewrite(&changes).unwrap();
            assert!(contains(&texts(&open(&new, locked::OWNER)), ADDRESS));
        } else {
            assert_eq!(lost.unwrap_err(), EditError::WrongKey, "{name}");
        }
    }
}

#[test]
fn only_the_attachment_is_encrypted_if_the_file_wants_it_so() {
    for new in both(&locked(locked::ATTACHMENT, locked::USER)) {
        let pdf = open(&new, locked::OWNER);
        assert!(contains(&texts(&pdf), locked::ATTACHED));
        let readable = readable(&new, 0, locked::USER);
        assert!(contains(&readable, "On the page") && contains(&readable, DRAWING));
        assert!(!contains(&readable, locked::ATTACHED));
    }
    // That stream does not say how it is encrypted, and nobody knows for certain.
    let text = String::from_utf8_lossy(locked::ATTACHMENT);
    let at = text.find("/Filter [/Crypt]").unwrap();
    let mut unnamed = locked::ATTACHMENT.to_vec();
    unnamed[at..][..16].copy_from_slice(b"/Nothing [/None]");
    let original = Original::open(&locked(&unnamed, locked::USER)).unwrap();
    let changes = changes(1);
    assert_eq!(original.rewrite(&changes), Err(EditError::Encrypted));
    // Nothing happens to it there.
    original
        .check(&changes, &original.append(&changes).unwrap())
        .unwrap();
}

/// Reorders the pages of the book, and leaves out those that are not in `sources`.
fn order(sources: &[usize]) -> Changes {
    Changes {
        pages: sources.iter().copied().map(Page::new).collect(),
        ..Changes::default()
    }
}

/// Returns the places in the book that `texts` have for a page.
fn told(texts: &[Vec<u8>], page: usize) -> Vec<&'static str> {
    let is_there = |place: &&str| contains(texts, &format!("{place} {page}"));
    locked::PLACES.into_iter().filter(is_there).collect()
}

#[test]
fn nothing_is_left_of_pages_deleted_from_a_protected_file() {
    let source = locked(locked::BOOK, locked::USER);
    let original = Original::open(&source).unwrap();
    for (sources, labels) in [
        (&[2, 0][..], &["Sheet 3", "Sheet 1"][..]),
        (&[1], &["Sheet 2"]),
        (&[0, 1], &["Sheet 1", "Sheet 2"]),
    ] {
        assert!(original.needs_rewrite(&order(sources)));
        let new = original.rewrite(&order(sources)).unwrap();
        for password in [locked::USER, locked::OWNER] {
            let texts = texts(&open(&new, password));
            for page in 0..3 {
                let expected: &[&str] = match sources.contains(&page) {
                    true => &locked::PLACES,
                    false => &[],
                };
                assert_eq!(told(&texts, page), expected, "{page} of {sources:?}");
            }
            assert!(contains(&texts, "For everybody") && !contains(&texts, "Picture"));
            let text = TextDocument::open(&locked(&new, password)).unwrap();
            assert_eq!(text.page_labels().unwrap(), labels);
        }
        // What could be read without a password still can, and nothing else.
        let open = readable(&new, 0, locked::USER);
        assert!(contains(&open, "For everybody") && !contains(&open, "Sheet"));
        assert!((0..3).all(|page| told(&open, page).is_empty()));
        assert!(Pdf::new_with_password(Arc::new(new), "").is_err());
    }
}

#[test]
fn moved_pages_of_a_protected_file_keep_their_names_secret() {
    let original = Original::open(&locked(locked::BOOK, locked::OWNER)).unwrap();
    let changes = order(&[2, 0, 1]);
    assert!(!original.needs_rewrite(&changes));
    let new = original.append(&changes).unwrap();
    original.check(&changes, &new).unwrap();
    let text = TextDocument::open(&locked(&new, locked::USER)).unwrap();
    let labels = ["Sheet 3", "Sheet 1", "Sheet 2"];
    assert_eq!(text.page_labels().unwrap(), labels);
    // The catalog has been written once more, with the names of the pages and of all places.
    let open = readable(&new, locked::BOOK.len(), locked::USER);
    assert!(contains(&open, "/PageLabels") && !contains(&open, "Sheet"));
    assert!((0..3).all(|page| told(&open, page).is_empty()));
}

#[test]
fn every_exception_stays_one() {
    let source = locked(locked::MIXED, locked::USER);
    let [appended, rewritten] = both(&source);
    let get = |pdf: &Pdf, path: &[&str]| -> Vec<u8> {
        let mut object = Object::Dict(pdf.xref().get(pdf.xref().root_id()).unwrap());
        for key in path {
            let dict = match object {
                Object::Dict(dict) => dict,
                Object::Stream(stream) => stream.dict().clone(),
                Object::Array(array) => array.flex_iter().next::<Dict<'_>>().unwrap(),
                _ => panic!("{path:?}"),
            };
            object = dict
                .get(key.as_bytes())
                .unwrap_or_else(|| panic!("{path:?}"));
        }
        match object {
            Object::Stream(stream) => stream.decoded().unwrap().into_owned(),
            Object::String(string) => string.to_vec(),
            _ => panic!("{path:?}"),
        }
    };
    for (new, start) in [(&appended, locked::MIXED.len()), (&rewritten, 0)] {
        let pdf = open(new, locked::OWNER);
        assert_eq!(get(&pdf, &["Open"]), b"For everybody");
        assert_eq!(get(&pdf, &["Old"]), b"The old way");
        assert_eq!(
            get(&pdf, &["Metadata"]),
            b"<rdf:RDF>of the document</rdf:RDF>"
        );
        assert_eq!(get(&pdf, &["Pages", "Kids", "Notes"]), b"On the page");
        let form = ["Pages", "Kids", "Resources", "XObject", "X", "Metadata"];
        assert_eq!(get(&pdf, &form), b"<rdf:RDF>of the form</rdf:RDF>");
        assert_eq!(
            get(&pdf, &["AcroForm", "Fields", "V", "Reason"]),
            b"To test it"
        );

        let open = readable(new, start, locked::USER);
        for text in [
            "The old way",
            "On the page",
            "of the form",
            "To test it",
            DRAWING,
        ] {
            assert!(!contains(&open, text), "{text}");
        }
        let all = readable(new, 0, locked::USER);
        for text in ["For everybody", "of the document", "of the page"] {
            assert!(contains(&all, text), "{text}");
        }
        // hayro would decrypt it.
        let is_signature = |object: Object<'_>| match object {
            Object::Dict(dict) => dict
                .get::<PdfString<'_>>(CONTENTS)
                .map(|text| text.to_vec()),
            _ => None,
        };
        let mut objects = raw_objects(new, 0, locked::USER).into_iter();
        let signature = objects.find_map(is_signature);
        assert_eq!(signature.unwrap(), [0x30, 0x82, 0, 1, 0xFF]);
    }
    // Packed, the strings would be encrypted in another way than the file has for them.
    assert!(!contains(&[rewritten.to_vec()], "/ObjStm"));
}

#[test]
fn markings_with_comments_change_and_go_without_leaving_anything_readable() {
    let color = [140, 235, 140];
    for (name, data) in locked::MARKED {
        let original = Original::open(&locked(data, locked::USER)).expect(name);
        let [marking] = &original.annotations(0)[..] else {
            panic!("{name}: one marking");
        };
        let comments: Vec<_> = marking.comments().collect();
        assert_eq!(comments, ["The comment", "The answer"], "{name}");
        assert_eq!(*marking.group, [0, 1, 2], "{name}");

        let mut changes = Changes::none(2);
        let recolored = Revised::Edited(Edit::recolored(color));
        changes.pages[0].revised.insert(marking.index, recolored);
        let appended = original.append(&changes).unwrap();
        let rewritten = original.rewrite(&changes).unwrap();
        for (new, start) in [(appended, data.len()), (rewritten, 0)] {
            let all = texts(&open(&new, locked::OWNER));
            let readable = readable(&new, start, locked::USER);
            for text in locked::COMMENT {
                assert!(contains(&all, text), "{name}: {text}");
                assert!(!contains(&readable, text), "{name}: {text}");
            }
            assert!(!contains(&readable, DRAWING), "{name}");
            let again = Original::open(&locked(&new, locked::USER)).unwrap();
            let again = again.annotations(0);
            let expected = marking.annotation.edited(&Edit::recolored(color));
            assert_eq!(again[0].annotation, expected);
            assert!(again[0].comments().eq(marking.comments()));
        }

        changes.pages[0]
            .revised
            .insert(marking.index, Revised::Deleted);
        assert!(original.needs_rewrite(&changes));
        let new = original.rewrite(&changes).unwrap();
        for password in [locked::USER, locked::OWNER] {
            let all = texts(&open(&new, password));
            assert!(contains(&all, "What is marked"), "{name}");
            for text in locked::COMMENT {
                assert!(!contains(&all, text), "{name}: {text}");
            }
        }
        assert!(
            Original::open(&locked(&new, locked::USER))
                .unwrap()
                .annotations(0)
                .is_empty()
        );
    }
}

#[test]
fn what_notes_say_can_only_be_read_with_a_password() {
    const SECRET: &str = "Geheim";
    let note = Annotation::Note(Note::new([20.0, 20.0], [255, 230, 51], SECRET));
    // One in Unicode as well, where each letter takes two bytes.
    let other = Annotation::Note(Note::new([60.0, 20.0], [255, 230, 51], "Türöffner"));
    for (name, data) in locked::FILES.into_iter().chain(locked::MARKED) {
        let original = Original::open(&locked(data, locked::USER)).expect(name);
        let mut changes = Changes::none(2);
        changes.pages[0].annotations = vec![note.clone(), other.clone()];
        for existing in original.annotations(0) {
            let rewritten = Revised::Edited(Edit::rewritten("Neu statt alt"));
            changes.pages[0].revised.insert(existing.index, rewritten);
        }
        let is_marked = !changes.pages[0].revised.is_empty();
        let appended = original.append(&changes).unwrap();
        let rewritten = original.rewrite(&changes).unwrap();
        for (new, start) in [(appended, data.len()), (rewritten, 0)] {
            let readable = readable(&new, start, locked::USER);
            let spread = String::from_utf8([0, b'T', 0].into()).unwrap();
            for text in [SECRET, "Neu statt alt", &spread, DRAWING] {
                assert!(!contains(&readable, text), "{name}: {text:?}");
            }
            for password in [locked::USER, locked::OWNER] {
                let again = Original::open(&locked(&new, password)).expect(name);
                let notes = again.annotations(0);
                let words: Vec<&str> = notes.iter().map(|e| &**e.annotation.text()).collect();
                let expected = ["Neu statt alt", SECRET, "Türöffner"];
                assert_eq!(words, expected[usize::from(!is_marked)..], "{name}");
            }
            // The answer stays, and the old comment is only there until it is saved.
            let all = texts(&open(&new, locked::OWNER));
            assert_eq!(contains(&all, locked::COMMENT[2]), is_marked, "{name}");
            if start == 0 {
                assert!(!contains(&all, locked::COMMENT[1]), "{name}");
            }
        }
    }
}

#[test]
fn what_is_filled_in_can_only_be_read_with_a_password() {
    use blatt_pdf::FieldValue;

    let option = |nth| FieldValue::Options {
        chosen: [nth].into(),
        top: 0,
    };
    for (name, password, data) in locked::FORMS {
        let original = Original::open(&locked(data, password)).unwrap();
        let form = original.form();
        assert_eq!(form.fields.len(), 3, "{name}");
        assert_eq!(&*form.fields[0].label, "Your name");
        assert_eq!(form.fields[0].value, FieldValue::text(locked::FORM_VALUE));
        let mut changes = Changes::none(1);
        changes.fields = [
            (0, FieldValue::text("Mülheim an der Ruhr")),
            (1, FieldValue::Button(Some(1))),
            (2, option(2)),
        ]
        .into();
        assert!(original.needs_rewrite(&changes));
        let appended = original.append(&changes).unwrap();
        original.check(&changes, &appended).unwrap();
        let rewritten = original.rewrite(&changes).unwrap();
        for (new, start) in [(appended, data.len()), (rewritten, 0)] {
            for password in [password, locked::OWNER] {
                let opened = Original::open(&locked(&new, password)).unwrap();
                let values: Vec<_> = opened.form().fields.iter().map(|f| &f.value).collect();
                assert_eq!(
                    values,
                    changes.fields.values().collect::<Vec<_>>(),
                    "{name}"
                );
                let old: File = data.into();
                assert_eq!(encryption(&new, password), encryption(&old, password));
            }
            // Neither the value nor the picture that shows it, and not what was there before.
            let open = readable(&new, start, password);
            for text in ["lheim", "Ruhr", "Third", "Helv 12 Tf", locked::FORM_VALUE] {
                assert!(!contains(&open, text), "{name}: {text}");
            }
            let all = texts(&self::open(&new, password));
            assert!(contains(&all, "lheim an der Ruhr") && contains(&all, "Third"));
            if start == 0 {
                assert!(!contains(&all, locked::FORM_VALUE), "{name}");
            }
        }
    }
}

#[test]
fn the_picture_of_a_protected_field_is_no_secret_to_whoever_fills_it_in() {
    use blatt_pdf::FieldValue;

    for (name, password, data) in locked::FORMS {
        let original = Original::open(&locked(data, password)).unwrap();
        let sheet = original.sheet(0, 0, 0).unwrap();
        // It never gets to the disk, so it can go without a password.
        let file = sheet.file(&FieldValue::text("Shown"), [0.0; 2]).unwrap();
        let pdf = open(&file, "");
        assert_eq!(pdf.pages().len(), 1, "{name}");
        assert!(contains(&texts(&pdf), "(Shown) Tj"), "{name}");
    }
}
