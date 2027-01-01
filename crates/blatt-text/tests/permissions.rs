use std::sync::Arc;

use blatt_testkit::locked;
use blatt_testkit::pdf::{self, encryption};
use blatt_text::{PdfFile, Permissions, TextDocument};

/// `/P` of a file that allows everything, as most programs write it.
const ALL: i64 = -4;
/// What is missing in [`ALL`] if only this is forbidden.
const NO_PRINTING: i64 = ALL - 4;
const NO_COPYING: i64 = ALL - 16;
const NOTHING: i64 = ALL - 4 - 16;

const PAGE: (&str, &str) = ("/MediaBox [0 0 200 300]", "BT /F 12 Tf (text) Tj ET");

/// Returns whether printing and copying is allowed.
fn read(data: Arc<[u8]>) -> (bool, bool) {
    read_with("", data)
}

/// Returns whether printing and copying is allowed to somebody with this password.
fn read_with(password: &str, data: impl Into<Arc<[u8]>>) -> (bool, bool) {
    let file = PdfFile::new(data).with_password(password);
    let doc = TextDocument::open(&file).expect("hayro should open the file");
    // Otherwise the encryption for tests would be a wrong one.
    assert!(!doc.page_text(0).unwrap().chars.is_empty());
    let Permissions { print, copy, .. } = doc.permissions();
    (print, copy)
}

fn protected(permissions: i64) -> Vec<u8> {
    pdf::protected(permissions, [PAGE]).to_vec()
}

fn unprotected() -> Vec<u8> {
    pdf::document([PAGE]).to_vec()
}

fn position(file: &[u8], text: &str) -> usize {
    let mut all = file.windows(text.len());
    all.rposition(|w| w == text.as_bytes()).expect("not found")
}

/// Returns where the last table with the positions of all objects begins.
fn table(file: &[u8]) -> usize {
    position(file, "\nxref\n") + 1
}

/// Returns the entries of the last trailer.
fn trailer(file: &[u8]) -> String {
    let start = position(file, "trailer\n<<") + "trailer\n<<".len();
    let end = position(file, ">>\nstartxref");
    String::from_utf8(file[start..end].to_vec()).unwrap()
}

/// Appends a trailer, as a program does that saves only what has changed.
fn update(mut file: Vec<u8>, entries: &str) -> Vec<u8> {
    let previous = table(&file);
    let start = file.len();
    let end = format!(
        "xref\n0 0\ntrailer\n<< {entries} /Prev {previous} >>\nstartxref\n{start}\n%%EOF\n"
    );
    file.extend(end.bytes());
    file
}

/// Replaces the table and its trailer with a stream that says the same.
fn with_xref_stream(mut file: Vec<u8>) -> Vec<u8> {
    let start = table(&file);
    let old = String::from_utf8(file[start..].to_vec()).unwrap();
    let is_entry = |line: &&str| line.ends_with(" n ");
    let positions = old.lines().filter(is_entry).map(|line| line[..10].parse());
    let mut positions: Vec<u32> = positions.collect::<Result<_, _>>().unwrap();
    positions.push(start as u32);
    let mut data = vec![0; 6];
    for position in &positions {
        data.push(1);
        data.extend(position.to_be_bytes());
        data.push(0);
    }
    let size = positions.len() + 1;
    let entries = trailer(&file).replace(&format!("/Size {}", size - 1), &format!("/Size {size}"));
    file.truncate(start);
    let head = format!(
        "{} 0 obj\n<</Type/XRef/W[1 4 1]{entries}/Length {}>>\nstream\n",
        size - 1,
        data.len()
    );
    file.extend(head.bytes());
    file.extend(data);
    file.extend(format!("\nendstream\nendobj\nstartxref\n{start}\n%%EOF\n").bytes());
    file
}

/// Makes the end of the file point nowhere, so that hayro has to repair it.
fn damaged(mut file: Vec<u8>) -> Vec<u8> {
    let start = position(&file, "startxref\n") + "startxref\n".len();
    file.truncate(start);
    file.extend(b"999999999\n%%EOF\n");
    file
}

#[test]
fn each_ban_is_read_with_and_without_a_sign() {
    // Without the bits for printing in full quality and for screen readers.
    let harmless = ALL - 2048 - 512;
    let cases = [
        (ALL, (true, true)),
        (NO_PRINTING, (false, true)),
        (NO_COPYING, (true, false)),
        (NOTHING, (false, false)),
        (harmless, (true, true)),
    ];
    for (permissions, expected) in cases {
        let unsigned = i64::from(permissions as u32);
        assert!(permissions < 0 && unsigned > 0);
        for p in [permissions, unsigned] {
            assert_eq!(read(protected(p).into()), expected, "/P {p}");
        }
    }
}

#[test]
fn pages_can_be_arranged_with_either_of_two_permissions() {
    let (change, assemble) = (8, 1024);
    let cases = [
        (ALL, true),
        (ALL - change, true),
        (ALL - assemble, true),
        (ALL - change - assemble, false),
    ];
    for (permissions, expected) in cases {
        let file = PdfFile::new(protected(permissions));
        let doc = TextDocument::open(&file).unwrap();
        assert_eq!(doc.permissions().arrange, expected, "/P {permissions}");
    }
}

#[test]
fn annotations_have_a_permission_of_their_own() {
    let (change, annotate, assemble) = (8, 32, 1024);
    for (permissions, arrange, notes) in [
        (ALL, true, true),
        (ALL - annotate, true, false),
        (ALL - change - assemble, false, true),
        (ALL - change - assemble - annotate, false, false),
    ] {
        let file = PdfFile::new(protected(permissions));
        let found = TextDocument::open(&file).unwrap().permissions();
        let found = (found.arrange, found.annotate);
        assert_eq!(found, (arrange, notes), "/P {permissions}");
    }
}

#[test]
fn files_without_encryption_allow_everything() {
    assert_eq!(read(unprotected().into()), (true, true));
    assert_eq!(read(with_xref_stream(unprotected()).into()), (true, true));
    assert_eq!(read(damaged(unprotected()).into()), (true, true));
}

#[test]
fn the_encryption_can_be_part_of_the_trailer() {
    let mut file = unprotected();
    let entries = trailer(&file);
    file.truncate(position(&file, "trailer\n"));
    let start = table(&file);
    // Its own `/EncryptMetadata` comes after the key that counts.
    let encryption = encryption(NO_COPYING);
    assert!(encryption.contains("/EncryptMetadata"));
    let end =
        format!("trailer\n<<{entries}/Encrypt{encryption}>>\nstartxref % here:\n{start}\n%%EOF");
    file.extend(end.bytes());
    assert_eq!(read(file.clone().into()), (true, false));
    assert_eq!(read(with_xref_stream(file).into()), (true, false));
}

#[test]
fn the_trailer_can_be_a_stream() {
    for (permissions, expected) in [(NO_PRINTING, (false, true)), (ALL, (true, true))] {
        let file = with_xref_stream(protected(permissions));
        assert!(!file.windows(7).any(|w| w == b"trailer"));
        assert_eq!(read(file.into()), expected);
    }
}

#[test]
fn only_the_trailer_in_use_counts() {
    let old = protected(NO_PRINTING);
    let entries = trailer(&old);
    let without = entries[..entries.find("/Encrypt").unwrap()].to_owned();
    let with = |permissions| format!("{without} /Encrypt {}", encryption(permissions));

    let newer = update(old.clone(), &with(NO_COPYING));
    assert_eq!(read(newer.into()), (true, false));
    assert_eq!(read(update(old.clone(), &entries).into()), (false, true));
    assert_eq!(read(update(old.clone(), &without).into()), (true, true));

    // In files for the web the end points to a trailer near the start.
    let mut web = old.clone();
    let more = format!("trailer\n<< {} >>\n", with(NOTHING));
    let end = format!("{more}startxref\n{}\n%%EOF\n", table(&old));
    web.extend(end.bytes());
    assert_eq!(read(web.into()), (false, true));
}

#[test]
fn bytes_that_look_like_an_encryption_forbid_nothing() {
    let text = format!("% /Encrypt {}\n{}", encryption(NOTHING), PAGE.1);
    let file = pdf::document([(PAGE.0, text)]);
    assert_eq!(read(Arc::clone(&file)), (true, true));
    assert_eq!(read(with_xref_stream(file.to_vec()).into()), (true, true));
}

#[test]
fn a_damaged_file_is_searched_for_its_encryption() {
    // Object 1 describes the encryption, object 2 is something else, and 99 does not exist.
    let hits = "\n/Encrypt 2 0 R /Encrypt 99 0 R /Encrypt 1 0 /Encrypt [1 0 R] /Encrypt \
                /Encrypt1 0 R /EncryptMetadata 1 0 R /Encrypted << /Filter /Standard /P 0 >> \
                /Encrypt << /Filter /Standard >> /Encrypt << /P 0 >> /Encrypt << /P 0 \
                /Encrypt << /Filter /Other /P 0 >> /Encrypt << \u{1}\u{2} << /Encrypt";
    for file in [
        protected(NO_COPYING),
        with_xref_stream(protected(NO_COPYING)),
    ] {
        let mut file = damaged(file);
        assert_eq!(read(file.clone().into()), (true, false));
        file.extend(hits.bytes());
        assert_eq!(read(file.into()), (true, false));
    }
    let mut file = damaged(unprotected());
    file.extend(hits.bytes());
    assert_eq!(read(file.into()), (true, true));
}

#[test]
fn the_bans_hold_for_users_but_not_for_the_owner() {
    for (name, data) in locked::FILES {
        assert_eq!(read_with(locked::USER, data), (false, false), "{name}");
        assert_eq!(read_with(locked::OWNER, data), (true, true), "{name}");
        let stream = with_xref_stream(data.to_vec());
        assert_eq!(
            read_with(locked::USER, stream.clone()),
            (false, false),
            "{name}"
        );
        assert_eq!(read_with(locked::OWNER, stream), (true, true), "{name}");
    }
}

#[test]
fn a_password_that_is_also_the_one_of_the_owner_counts_as_that() {
    for (name, data) in locked::SAME {
        assert_eq!(read_with(locked::USER, data), (true, true), "{name}");
    }
}

#[test]
fn a_file_that_opens_without_a_password_keeps_its_bans() {
    // hayro opens it with any password, because the empty one is right.
    for password in ["", "something", locked::OWNER] {
        assert_eq!(read_with(password, protected(NOTHING)), (false, false));
    }
}

#[test]
fn the_owner_of_a_damaged_file_is_known_only_for_certain() {
    for (name, data) in locked::FILES {
        let file = damaged(data.to_vec());
        assert_eq!(
            read_with(locked::USER, file.clone()),
            (false, false),
            "{name}"
        );
        // The older encryptions need the trailer to check a password.
        let is_known = name.starts_with("AES, 256");
        assert_eq!(
            read_with(locked::OWNER, file),
            (is_known, is_known),
            "{name}"
        );
    }
}
