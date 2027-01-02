//! The opened file, from which every changed version is calculated.

use std::collections::HashMap;
use std::fmt;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::{Arc, OnceLock};

use blatt_file::PdfFile;
use hayro_syntax::{DecryptionError, LoadPdfError, Pdf};

use crate::existing::List;
use crate::form::{self, FieldId, Filled, Form, Sheet};
use crate::protection::Protection;
use crate::signed::Signature;
use crate::traces::Traces;
use crate::xref::Newest;
use crate::{Changes, Existing, append, find, pages, rewrite, signed};

/// Error returned when a file cannot be changed.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum EditError {
    /// hayro cannot read the file.
    Unreadable,
    /// The file is encrypted in a way that is not known for certain. Whatever would be written now
    /// could be readable for everybody, or for nobody.
    Encrypted,
    /// The password does not lead to a key that fits the file.
    WrongKey,
    /// The system gives no random numbers, which it takes to encrypt.
    NoRandomNumbers,
    /// Nothing can be appended because the cross-references are damaged. Rewriting may work.
    Damaged,
    /// The tree of pages is damaged, and what is a page can only be guessed.
    NoPageTree,
    /// The changes do not fit the file; the text says what is wrong.
    InvalidChanges(&'static str),
    /// The new file would be larger than 2 GB, more than hayro can open.
    TooLarge,
    /// The new file does not have as many pages as it should.
    WrongPageCount { expected: usize, found: usize },
}

impl fmt::Display for EditError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Unreadable => f.write_str("cannot read the file"),
            Self::Encrypted => f.write_str("cannot encrypt anything the way the file is"),
            Self::WrongKey => f.write_str("the password does not lead to the key of the file"),
            Self::NoRandomNumbers => f.write_str("the system gives no random numbers"),
            Self::Damaged => f.write_str("cannot append to a file with damaged cross-references"),
            Self::NoPageTree => f.write_str("cannot tell what the pages of the damaged file are"),
            Self::InvalidChanges(what) => write!(f, "cannot write {what}"),
            Self::TooLarge => f.write_str("the changed file would be too large"),
            Self::WrongPageCount { expected, found } => {
                write!(
                    f,
                    "the changed file has {found} pages instead of {expected}"
                )
            }
        }
    }
}

impl std::error::Error for EditError {}

/// A PDF file as it was opened, to write changed versions of it.
///
/// Both ways of writing take all [`Changes`] since then and return a whole file. They never
/// change the original, and the same changes always lead to the same bytes.
///
/// If the original is encrypted, so is all that is written, with the same key and the same ciphers.
/// Its passwords and bans stay as they are. Most ciphers take random numbers, so these files are
/// different each time.
///
/// | | [`append`](Self::append) | [`rewrite`](Self::rewrite) |
/// |---|---|---|
/// | The original | stays byte for byte | only what is still in use |
/// | Pages that are left out | are still in the file | are gone |
/// | Damaged files | [`EditError::Damaged`] | are repaired |
///
/// # Examples
///
/// ```
/// use blatt_pdf::{Changes, Original, PdfFile};
///
/// let file = PdfFile::new(blatt_testkit::pdf::a4("", "0 0 100 100 re f"));
/// let original = Original::open(&file)?;
/// let mut changes = Changes::none(original.page_count());
/// changes.pages[0].quarter_turns = 1;
///
/// let turned = original.append(&changes)?;
/// assert!(turned.starts_with(file.data()));
/// original.check(&changes, &turned)?;
/// # Ok::<(), blatt_pdf::EditError>(())
/// ```
pub struct Original {
    pub(crate) data: Arc<[u8]>,
    /// The same bytes, with the password that opens them.
    file: PdfFile,
    pub(crate) pdf: Pdf,
    /// The newest cross-references, or `None` if any of them are damaged.
    pub(crate) newest: Option<Newest>,
    /// `None` if the file is not encrypted.
    pub(crate) protection: Option<Protection>,
    /// Read when somebody asks for it, since most files have none.
    form: OnceLock<Arc<Form>>,
}

impl fmt::Debug for Original {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Original")
            .field("bytes", &self.data.len())
            .field("pages", &self.page_count())
            .field("newest", &self.newest)
            .finish_non_exhaustive()
    }
}

impl Original {
    /// Reads the structure of a file.
    ///
    /// All objects are looked at once, so this takes longer than what comes after it and should
    /// be done in the background.
    ///
    /// # Errors
    ///
    /// Returns [`EditError::Unreadable`] if hayro cannot open the file. If it is encrypted,
    /// returns [`EditError::WrongKey`] unless the password leads to its key, and
    /// [`EditError::Encrypted`] if it is not known how to encrypt what is new.
    pub fn open(file: &PdfFile) -> Result<Self, EditError> {
        catch(|| {
            let pdf = load(file)?;
            let newest = Newest::read(file.data(), &pdf);
            let is_encrypted = match &newest {
                Some(newest) => newest.is_encrypted,
                // Any mention will do, since hayro does not say which trailer it has taken.
                None => find(file.data(), b"/Encrypt").is_some(),
            };
            let protection = is_encrypted.then(|| Protection::find(file, &pdf));
            Ok(Self {
                protection: protection.transpose()?,
                data: Arc::clone(file.data()),
                file: file.clone(),
                pdf,
                newest,
                form: OnceLock::new(),
            })
        })
    }

    /// Returns the file as it was opened.
    pub fn file(&self) -> &PdfFile {
        &self.file
    }

    /// Returns the number of pages.
    pub fn page_count(&self) -> usize {
        self.pdf.pages().len()
    }

    /// Returns whether nothing can be appended because the file is damaged.
    ///
    /// [`rewrite`](Self::rewrite) repairs it, if there is enough left of it.
    pub fn is_damaged(&self) -> bool {
        self.newest.is_none()
    }

    /// Returns whether somebody has signed the file, and what that means for changes.
    ///
    /// Whoever checks the signature later can take every change for a forgery that it does not allow,
    /// and after [`rewrite`](Self::rewrite) there is nothing left to check.
    pub fn signature(&self) -> Signature {
        catch(|| Ok(signed::signature(&self.pdf))).unwrap_or(Signature::None)
    }

    /// Returns whether somebody has signed the file.
    pub fn is_signed(&self) -> bool {
        self.signature() != Signature::None
    }

    /// Returns the form of the file with everything that it takes to fill it in. The first call reads
    /// it, which takes some milliseconds.
    pub fn form(&self) -> &Arc<Form> {
        self.form
            .get_or_init(|| Arc::new(form::form(&self.pdf, true)))
    }

    /// Prepares pictures of a field, to show while somebody fills it in. `widget` is its place in
    /// [`Field::widgets`](crate::Field::widgets), and the user has turned its page by so many
    /// `quarter_turns`.
    ///
    /// # Errors
    ///
    /// Returns an error if there is no such field, or if its fonts are damaged.
    pub fn sheet(
        &self,
        field: FieldId,
        widget: usize,
        quarter_turns: u8,
    ) -> Result<Sheet, EditError> {
        let form = Arc::clone(self.form());
        catch(|| Sheet::new(self, form, field, widget, quarter_turns))
    }

    /// Returns whether these changes have to be saved with [`rewrite`](Self::rewrite).
    ///
    /// That is so if a page or an annotation has been left out or has another text, or if a field has
    /// had another value, because the old one would stay in the file otherwise. It is also so if
    /// nothing can be appended to the file, and if pages have moved in a file whose links count them
    /// instead of naming their objects. To find that out takes a while.
    pub fn needs_rewrite(&self, changes: &Changes) -> bool {
        if self.is_damaged()
            || changes.pages.len() < self.page_count()
            || changes.has_lost_words()
            || self.loses_values(changes)
        {
            return true;
        }
        let traces = || {
            let filled = Filled::default();
            Traces::find(&self.pdf, &[], changes, &HashMap::new(), &filled)
        };
        catch(|| Ok(traces().goes_beyond_labels())).unwrap_or(true)
    }

    /// Returns whether the file has values of fields that are not to be in the new one. This is quick.
    pub fn loses_values(&self, changes: &Changes) -> bool {
        !changes.fields.is_empty() && form::loses_values(self.form(), &changes.fields)
    }

    /// Returns the annotations of a page that [`Page::revised`](crate::Page::revised) can change,
    /// in the order in which they are drawn: the markings of text, and the notes. Those that nobody
    /// is to see are left out, and so are notes that only answer others.
    ///
    /// If hayro panics on them, there are none.
    pub fn annotations(&self, page: usize) -> Vec<Existing> {
        annotations(&self.pdf, page)
    }

    /// Appends what is different to the original, in the form that it already uses.
    ///
    /// This is quick enough to be done after every change, but does not check the result: whoever
    /// shows it opens it anyway. Before it is saved, it has to pass [`check`](Self::check).
    ///
    /// Without any changes, the original comes back.
    ///
    /// # Errors
    ///
    /// Returns [`EditError::Damaged`] if nothing can be appended to this file, and an error if
    /// the changes do not fit it.
    pub fn append(&self, changes: &Changes) -> Result<Arc<[u8]>, EditError> {
        pages::check(changes, self.page_count())?;
        catch(|| append::append(self, changes))
    }

    /// Writes the file anew with nothing but the objects that are still in use, and checks it.
    ///
    /// Nothing is left of a page that has been left out: neither links, bookmarks and names that
    /// lead to it, nor its form fields, nor what the structure for screen readers says about it.
    /// The same goes for an annotation, with its comment and the answers to it, for a text that has
    /// been replaced, and for what has been in a field.
    /// The title of the file, its other properties and attached files stay as they are.
    ///
    /// # Errors
    ///
    /// Returns [`EditError::NoPageTree`] or [`EditError::WrongPageCount`] if the file is too
    /// damaged to be saved, and an error if the changes do not fit it.
    pub fn rewrite(&self, changes: &Changes) -> Result<Arc<[u8]>, EditError> {
        pages::check(changes, self.page_count())?;
        let file = catch(|| rewrite::rewrite(self, changes))?.into();
        self.check(changes, &file)?;
        Ok(file)
    }

    /// Opens `file`, which has been written with `changes`, and counts its pages. If the original
    /// is encrypted, `file` has to be so with the same key.
    ///
    /// # Errors
    ///
    /// Returns [`EditError::Unreadable`] if it does not open, [`EditError::WrongPageCount`] if
    /// pages are missing or there are too many, and [`EditError::Encrypted`] or
    /// [`EditError::WrongKey`] if it is not protected like the original. Then it must not be saved.
    pub fn check(&self, changes: &Changes, file: &Arc<[u8]>) -> Result<(), EditError> {
        let expected = changes.pages.len();
        let found = catch(|| {
            let file = self.file.with_data(Arc::clone(file));
            let pdf = load(&file)?;
            if let Some(protection) = &self.protection
                && Protection::find(&file, &pdf)?.key != protection.key
            {
                return Err(EditError::Encrypted);
            }
            Ok(pdf.pages().len())
        })?;
        if found == expected {
            Ok(())
        } else {
            Err(EditError::WrongPageCount { expected, found })
        }
    }
}

/// Does the same as [`Original::annotations`] for a file that is not to be changed, and has been
/// opened with hayro already.
pub fn annotations(pdf: &Pdf, page: usize) -> Vec<Existing> {
    let read = || {
        let page = pdf.pages().get(page);
        Ok(page.map(|page| List::of(page).existing(page)))
    };
    catch(read).ok().flatten().unwrap_or_default()
}

fn load(file: &PdfFile) -> Result<Pdf, EditError> {
    // hayro takes `Arc<T>` with a sized `T`, so the shared slice is wrapped once more.
    let data = Arc::new(Arc::clone(file.data()));
    Pdf::new_with_password(data, file.password()).map_err(|e| match e {
        LoadPdfError::Decryption(DecryptionError::PasswordProtected) => EditError::WrongKey,
        LoadPdfError::Decryption(_) => EditError::Encrypted,
        LoadPdfError::Invalid => EditError::Unreadable,
    })
}

/// Runs `read`, and takes the file for unreadable if hayro panics on it.
fn catch<T>(read: impl FnOnce() -> Result<T, EditError>) -> Result<T, EditError> {
    catch_unwind(AssertUnwindSafe(read)).unwrap_or(Err(EditError::Unreadable))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_panic_while_reading_becomes_an_error() {
        assert_eq!(catch(|| Ok(1)), Ok(1));
        let panicked = catch(|| -> Result<i32, _> { panic!("expected by this test") });
        assert_eq!(panicked, Err(EditError::Unreadable));
    }

    #[test]
    fn the_original_can_move_between_threads() {
        fn assert_send_sync<T: Send + Sync>() {}
        assert_send_sync::<Original>();
    }
}
