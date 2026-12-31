//! A PDF file in memory, together with the password that opens it.
//!
//! A document is opened several times from the same bytes: for each part of the program that
//! reads it, once more for printing, and again after a page has brought the renderer down. All
//! of them take a [`PdfFile`], so none can forget the password.

use std::fmt;
use std::sync::Arc;

/// The bytes of a PDF file and its password; clones share both.
///
/// The password lives as long as the last clone. It is never part of any output: `Debug` leaves
/// it out, and there is no `Display`.
#[derive(Clone)]
pub struct PdfFile {
    data: Arc<[u8]>,
    /// Empty if there is none, which is the same to the PDF standard.
    password: Arc<str>,
}

impl PdfFile {
    /// Creates a file that opens without a password.
    ///
    /// # Examples
    ///
    /// ```
    /// use blatt_file::PdfFile;
    ///
    /// let file = PdfFile::new(b"%PDF-1.7".to_vec());
    /// assert_eq!(file.password(), "");
    /// assert_eq!(file.with_password("secret").password(), "secret");
    /// ```
    pub fn new(data: impl Into<Arc<[u8]>>) -> Self {
        Self {
            data: data.into(),
            password: Arc::default(),
        }
    }

    /// Returns the same file with this password, whether it is the right one or not.
    #[must_use]
    pub fn with_password(&self, password: &str) -> Self {
        Self {
            data: Arc::clone(&self.data),
            password: password.into(),
        }
    }

    /// Returns another version of the file, which opens with the same password.
    #[must_use]
    pub fn with_data(&self, data: impl Into<Arc<[u8]>>) -> Self {
        Self {
            data: data.into(),
            password: Arc::clone(&self.password),
        }
    }

    /// Returns the bytes as they are on disk.
    pub fn data(&self) -> &Arc<[u8]> {
        &self.data
    }

    /// Returns the password, which is empty for a file without one.
    ///
    /// Only for whatever decrypts the file. It must not get into messages, logs or settings.
    pub fn password(&self) -> &str {
        &self.password
    }
}

impl fmt::Debug for PdfFile {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        // Not even whether there is a password, or how long it is.
        f.debug_struct("PdfFile")
            .field("bytes", &self.data.len())
            .finish_non_exhaustive()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nothing_shows_the_password() {
        let file = PdfFile::new(*b"%PDF-1.7").with_password("open sesame");
        assert_eq!(format!("{file:?}"), "PdfFile { bytes: 8, .. }");
        assert_eq!(format!("{:?}", file.clone()), format!("{file:?}"));
    }

    #[test]
    fn a_password_leaves_the_file_as_it_was() {
        let file = PdfFile::new(*b"%PDF-1.7");
        let opened = file.with_password("one");
        assert!(Arc::ptr_eq(file.data(), opened.data()));
        assert_eq!((file.password(), opened.password()), ("", "one"));
        assert_eq!(opened.with_password("").password(), "");
    }
}
