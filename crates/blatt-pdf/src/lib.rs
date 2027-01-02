//! PDF core of Blatt: writes changes into PDF files.
//!
//! [`Original`] is a file as it was opened. Together with the [`Changes`] since then it gives the
//! bytes of the changed file, which are shown and saved. There are two ways to write them:
//! appending to the original, and writing everything anew.
//!
//! Files are read with hayro-syntax, the same parser that draws them. What Blatt shows is what
//! it saves, even if a file is damaged and other parsers would understand it differently.
//!
//! [`Document`] only looks at the header and the trailing `startxref`, which takes the same time
//! for 5 pages as for 5,000.
//!
//! The crate has no UI dependencies and runs headless (CLI, tests, fuzzing).

mod annotation;
mod append;
mod changes;
mod existing;
mod form;
mod id;
mod missing;
mod original;
mod pages;
mod protection;
mod rewrite;
mod signed;
mod traces;
mod value;
mod write;
mod xref;

pub use blatt_file::PdfFile;
pub use changes::{
    Annotation, Changes, Edit, Layer, Markup, MarkupKind, Note, Page, Quad, Revised,
};
pub use existing::{Comment, Existing, MAX_TEXT, Undrawn, clean as clean_text, undrawn};
pub use form::{
    Choice, Field, FieldId, FieldKind, FieldValue, Form, Layout, MAX_FIELD_TEXT, Rows, Sheet,
    Style, Widget, form,
};
pub use original::{EditError, Original, annotations};
pub use signed::Signature;

use std::fmt;
use std::sync::Arc;

// How far this crate looks for the header and for the last `startxref`, because files may
// have other data around them.
const HEADER_WINDOW: usize = 1024;
const TAIL_WINDOW: usize = 1024;
const STARTXREF: &[u8] = b"startxref";
/// Most bytes of a file that is written, because hayro cannot open larger ones.
const MAX_LEN: usize = i32::MAX as usize;

/// PDF version declared in the file header, such as 1.7 or 2.0.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Version {
    pub major: u8,
    pub minor: u8,
}

impl fmt::Display for Version {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}.{}", self.major, self.minor)
    }
}

/// Error returned by [`Document::open`].
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum Error {
    /// No `%PDF-` marker within the first 1024 bytes.
    NotAPdf,
    /// The `%PDF-` marker is not followed by a `major.minor` version.
    BadVersion,
    /// No `startxref` keyword within the last 1024 bytes.
    MissingStartXref,
    /// The `startxref` offset is missing or points past the end of the file.
    BadStartXref,
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::NotAPdf => "not a PDF file (missing %PDF- header)",
            Self::BadVersion => "unreadable PDF version in header",
            Self::MissingStartXref => "missing startxref at end of file",
            Self::BadStartXref => "startxref points to an invalid offset",
        })
    }
}

impl std::error::Error for Error {}

/// An opened PDF file.
///
/// The bytes are held in an [`Arc`] so that renderer and parser can share
/// them without copying.
#[derive(Debug, Clone)]
pub struct Document {
    data: Arc<[u8]>,
    header_offset: usize,
    version: Version,
    startxref: usize,
}

impl Document {
    /// Opens a PDF from its bytes, reading only the header and the trailer offset.
    ///
    /// # Errors
    ///
    /// Returns [`Error::NotAPdf`] or [`Error::BadVersion`] if the header is
    /// missing or malformed, and [`Error::MissingStartXref`] or
    /// [`Error::BadStartXref`] if the cross-reference offset cannot be found.
    ///
    /// # Examples
    ///
    /// ```
    /// let pdf = b"%PDF-1.7\nxref\ntrailer\n<<>>\nstartxref\n9\n%%EOF\n";
    /// let doc = blatt_pdf::Document::open(pdf.to_vec())?;
    /// assert_eq!(doc.version().to_string(), "1.7");
    /// assert_eq!(doc.startxref(), 9);
    /// # Ok::<(), blatt_pdf::Error>(())
    /// ```
    pub fn open(data: impl Into<Arc<[u8]>>) -> Result<Self, Error> {
        let data = data.into();
        let (header_offset, version) = parse_header(&data)?;
        let startxref = parse_startxref(&data, TAIL_WINDOW)?;
        Ok(Self {
            data,
            header_offset,
            version,
            startxref,
        })
    }

    /// Returns the version declared in the header.
    pub fn version(&self) -> Version {
        self.version
    }

    /// Returns the number after the last `startxref`, which tells where the most recent
    /// cross-reference section is.
    ///
    /// It is returned as it stands in the file, and only known to be smaller than the
    /// length of the file. If there is data before the header, it may count from the first
    /// byte or from `%PDF-`; see [`header_offset`](Self::header_offset).
    pub fn startxref(&self) -> usize {
        self.startxref
    }

    /// Returns the number of bytes before `%PDF-`.
    ///
    /// Non-zero for files with leading garbage, which some producers emit.
    pub fn header_offset(&self) -> usize {
        self.header_offset
    }

    /// Returns the raw bytes of the file.
    pub fn bytes(&self) -> &[u8] {
        &self.data
    }
}

fn is_pdf_whitespace(b: u8) -> bool {
    matches!(b, b'\0' | b'\t' | b'\n' | b'\x0C' | b'\r' | b' ')
}

fn find(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    haystack.windows(needle.len()).position(|w| w == needle)
}

fn rfind(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    haystack.windows(needle.len()).rposition(|w| w == needle)
}

fn parse_header(data: &[u8]) -> Result<(usize, Version), Error> {
    let window = &data[..data.len().min(HEADER_WINDOW)];
    let start = find(window, b"%PDF-").ok_or(Error::NotAPdf)?;
    match &data[start + 5..] {
        [major @ b'0'..=b'9', b'.', minor @ b'0'..=b'9', ..] => Ok((
            start,
            Version {
                major: major - b'0',
                minor: minor - b'0',
            },
        )),
        _ => Err(Error::BadVersion),
    }
}

/// Reads the number after the last `startxref`, which has to be in the last `window` bytes.
fn parse_startxref(data: &[u8], window: usize) -> Result<usize, Error> {
    let tail = &data[data.len().saturating_sub(window)..];
    // Incremental updates append a new trailer each; only the last one is current.
    let pos = rfind(tail, STARTXREF).ok_or(Error::MissingStartXref)?;
    let after = &tail[pos + STARTXREF.len()..];
    let skip = after.iter().take_while(|&&b| is_pdf_whitespace(b)).count();
    let digits = &after[skip..];
    let len = digits.iter().take_while(|b| b.is_ascii_digit()).count();
    if len == 0 {
        return Err(Error::BadStartXref);
    }
    let offset = std::str::from_utf8(&digits[..len])
        .ok()
        .and_then(|s| s.parse::<usize>().ok())
        .ok_or(Error::BadStartXref)?;
    if offset >= data.len() {
        return Err(Error::BadStartXref);
    }
    Ok(offset)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn minimal(prefix: &str) -> (Vec<u8>, usize) {
        let body = format!("{prefix}%PDF-1.7\n1 0 obj\n<< /Type /Catalog >>\nendobj\n");
        let xref = body.len();
        let pdf = format!(
            "{body}xref\n0 1\n0000000000 65535 f \ntrailer\n<< /Size 1 /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n"
        );
        (pdf.into_bytes(), xref)
    }

    #[test]
    fn opens_minimal_pdf() {
        let (pdf, xref) = minimal("");
        let doc = Document::open(pdf).unwrap();
        assert_eq!(doc.version(), Version { major: 1, minor: 7 });
        assert_eq!(doc.version().to_string(), "1.7");
        assert_eq!(doc.startxref(), xref);
        assert_eq!(doc.header_offset(), 0);
    }

    #[test]
    fn data_before_the_header_leaves_startxref_as_it_is() {
        let (pdf, xref) = minimal("garbage\n");
        let doc = Document::open(pdf).unwrap();
        assert_eq!((doc.header_offset(), doc.startxref()), (8, xref));
        assert!(doc.bytes()[doc.startxref()..].starts_with(b"xref"));

        // The data was put in front of a file that was complete before.
        let (pdf, xref) = minimal("");
        let doc = Document::open([b"garbage\n", &pdf[..]].concat()).unwrap();
        assert_eq!((doc.header_offset(), doc.startxref()), (8, xref));
        let table = doc.header_offset() + doc.startxref();
        assert!(doc.bytes()[table..].starts_with(b"xref"));
    }

    #[test]
    fn the_header_has_to_be_near_the_start() {
        let start = |before: usize| Document::open([vec![b' '; before], minimal("").0].concat());
        assert_eq!(start(1019).unwrap().header_offset(), 1019);
        assert_eq!(start(1020).unwrap_err(), Error::NotAPdf);
    }

    #[test]
    fn uses_last_startxref_after_incremental_update() {
        let (mut pdf, _) = minimal("");
        let second = pdf.len();
        pdf.extend_from_slice(
            format!("xref\n0 1\n0000000000 65535 f \ntrailer\n<< /Size 1 >>\nstartxref\n{second}\n%%EOF\n")
                .as_bytes(),
        );
        assert_eq!(Document::open(pdf).unwrap().startxref(), second);
    }

    #[test]
    fn rejects_non_pdf() {
        let err = Document::open(b"hello world".to_vec()).unwrap_err();
        assert_eq!(err, Error::NotAPdf);
    }

    #[test]
    fn rejects_bad_version() {
        let err = Document::open(b"%PDF-x.y\nstartxref\n0\n%%EOF".to_vec()).unwrap_err();
        assert_eq!(err, Error::BadVersion);
    }

    #[test]
    fn rejects_missing_startxref() {
        let err = Document::open(b"%PDF-1.4\n%%EOF\n".to_vec()).unwrap_err();
        assert_eq!(err, Error::MissingStartXref);
    }

    #[test]
    fn rejects_offset_past_end() {
        let err = Document::open(b"%PDF-1.4\nstartxref\n999999\n%%EOF\n".to_vec()).unwrap_err();
        assert_eq!(err, Error::BadStartXref);
    }

    #[test]
    fn rejects_empty_input() {
        assert_eq!(Document::open(Vec::new()).unwrap_err(), Error::NotAPdf);
    }
}
