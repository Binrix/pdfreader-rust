//! Encrypted PDF files that need a password.
//!
//! `tools/make-locked-pdfs.ps1` has written them, with the hashes and ciphers of .NET and Windows.
//! They forbid printing and copying, and all but [`ATTACHMENT`], [`MIXED`], [`BOOK`], [`MARKED`]
//! and [`FORMS`] have two pages with text, an outline, page labels and links.

/// The password for users of all files, which leaves the bans in place.
pub const USER: &str = "Schlüssel";
/// The password of the owner, who may do everything.
pub const OWNER: &str = "Eigentümer 5 €";
/// What the first page says.
pub const TEXT: &str = "Grün ist die Tür";

/// One file for each kind of encryption, by name.
pub const FILES: [(&str, &[u8]); 5] = [
    ("RC4, 40 bits", include_bytes!("locked/rc4-40.pdf")),
    ("RC4, 128 bits", include_bytes!("locked/rc4-128.pdf")),
    ("AES, 128 bits", include_bytes!("locked/aes-128.pdf")),
    // Of an extension by Adobe, before the standard had its own with better hashes.
    (
        "AES, 256 bits, old",
        include_bytes!("locked/aes-256-r5.pdf"),
    ),
    ("AES, 256 bits", include_bytes!("locked/aes-256.pdf")),
];

/// Files whose owner has the same password as the users, [`USER`].
pub const SAME: [(&str, &[u8]); 2] = [
    ("RC4, 128 bits", include_bytes!("locked/rc4-128-same.pdf")),
    ("AES, 256 bits", include_bytes!("locked/aes-256-same.pdf")),
];

/// Files that open without a password, but have one for the owner, [`OWNER`]. They forbid to change
/// the pages as well, but not to add annotations. The first one has no `/ID`, which is a part of
/// its key.
pub const OPEN: [(&str, &[u8]); 2] = [
    ("RC4, 128 bits", include_bytes!("locked/rc4-128-open.pdf")),
    ("AES, 256 bits", include_bytes!("locked/aes-256-open.pdf")),
];

/// The same with other bans: on annotations, but not on changing the pages, and on both.
pub const NO_NOTES: &[u8] = include_bytes!("locked/aes-128-no-notes.pdf");
pub const NO_CHANGES: &[u8] = include_bytes!("locked/aes-128-no-changes.pdf");

/// Files whose first page has a highlight with a comment in a window, and an answer to it.
pub const MARKED: [(&str, &[u8]); 2] = [
    ("RC4, 128 bits", include_bytes!("locked/rc4-128-marked.pdf")),
    (
        "AES, 256 bits, old",
        include_bytes!("locked/aes-256-r5-marked.pdf"),
    ),
];
/// What these files say about the marking: who has made it, the comment and the answer.
pub const COMMENT: [&str; 3] = ["The author", "The comment", "The answer"];

/// Files with a form: a field with a text, [`FORM_VALUE`], two buttons, and a choice of three. The
/// first and the last one open without a password. The first one lets people fill in the form and do
/// nothing else, and the last one turn and move its pages only.
pub const FORMS: [(&str, &str, &[u8]); 3] = [
    (
        "RC4, 128 bits",
        "",
        include_bytes!("locked/rc4-128-form.pdf"),
    ),
    (
        "AES, 128 bits",
        USER,
        include_bytes!("locked/aes-128-form.pdf"),
    ),
    (
        "AES, 256 bits",
        "",
        include_bytes!("locked/aes-256-form.pdf"),
    ),
];
pub const FORM_VALUE: &str = "Old value";

/// A file with AES whose key has only 40 bits, which are filled up in a way that no standard says.
pub const SHORT_KEY: &[u8] = include_bytes!("locked/aes-128-short-key.pdf");

/// A file of which only the attachment is encrypted, a stream that says [`ATTACHED`].
pub const ATTACHMENT: &[u8] = include_bytes!("locked/attachment.pdf");
pub const ATTACHED: &str = "What is attached";

/// A file with AES for streams and RC4 for strings. Everybody can read the metadata of the document
/// and of its page, the signature, and the stream `/Open` of the catalog. The stream `/Old` there
/// is encrypted with RC4.
pub const MIXED: &[u8] = include_bytes!("locked/mixed.pdf");

/// A file with AES and three pages, which tells about each of them in all of [`PLACES`]. Everybody
/// can read the metadata, which say `For everybody` and have a picture of the first page.
pub const BOOK: &[u8] = include_bytes!("locked/book.pdf");
/// The words in [`BOOK`] that have the number of a page after them, counted from 0: on the page, and
/// in its bookmark, the name that leads to it, the structure, and the name and value of its field.
pub const PLACES: [&str; 6] = ["Content", "Chapter", "Place", "Figure", "Field", "Value"];
