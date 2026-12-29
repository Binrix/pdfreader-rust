//! Encrypted PDF files that need a password.
//!
//! `tools/make-locked-pdfs.ps1` has written them, with hashes and ciphers of its own. All of them
//! have two pages with text, an outline, page labels and links, and they forbid printing and
//! copying.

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
