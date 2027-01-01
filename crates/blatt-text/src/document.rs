//! An open document for reading text and navigation.

use std::collections::HashMap;
use std::fmt;
use std::ops::ControlFlow;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::{Arc, OnceLock};

use blatt_crypt::Encryption;
use blatt_file::PdfFile;
use hayro_interpret::hayro_syntax::Pdf;
use hayro_interpret::hayro_syntax::object::ObjRef;
use hayro_interpret::kurbo::Rect as KurboRect;
use hayro_interpret::{
    Context, InterpreterCache, InterpreterSettings, RenderContent, interpret_page,
};

use crate::Error;
use crate::extract::Collector;
use crate::layout::PageText;
use crate::nav::{Destination, Link, NamedDests, Nav, OutlineItem, page_transform};
use crate::permissions::Permissions;
use crate::search::{SearchMatch, SearchQuery};

/// A PDF opened for reading text, outline, labels, links and permissions.
///
/// It is `Send` and `Sync`: pages can be extracted on several threads at once.
/// Parsing is independent of any renderer, so a document shown by the render
/// backend is opened here a second time from the same file.
pub struct TextDocument {
    /// Its password tells what the reader may do.
    file: PdfFile,
    pdf: Pdf,
    page_index: HashMap<ObjRef, usize>,
    names: OnceLock<NamedDests>,
}

impl fmt::Debug for TextDocument {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("TextDocument")
            .field("pages", &self.page_count())
            .finish_non_exhaustive()
    }
}

impl TextDocument {
    /// Parses the document's structure; page contents are read on demand.
    ///
    /// # Errors
    ///
    /// Returns [`Error::Load`] if hayro cannot parse the file, or not decrypt it with its password.
    pub fn open(file: &PdfFile) -> Result<Self, Error> {
        // hayro takes `Arc<T>` with a sized `T`, so the shared slice is wrapped once more.
        let data = Arc::new(Arc::clone(file.data()));
        let pdf = catch_unwind(|| Pdf::new_with_password(data, file.password()))
            .map_err(|_| Error::Load("parser panicked".into()))?
            .map_err(|e| Error::Load(e.to_string()))?;
        let page_index = pdf
            .pages()
            .iter()
            .enumerate()
            .filter_map(|(i, page)| Some((ObjRef::from(page.raw().obj_id()?), i)))
            .collect();
        Ok(Self {
            file: file.clone(),
            pdf,
            page_index,
            names: OnceLock::new(),
        })
    }

    /// Returns what hayro has read, for those that read something else in it than text.
    pub fn pdf(&self) -> &Pdf {
        &self.pdf
    }

    /// Returns the number of pages.
    pub fn page_count(&self) -> usize {
        self.pdf.pages().len()
    }

    /// Extracts the text of one page.
    ///
    /// # Errors
    ///
    /// Returns [`Error::PageOutOfRange`] for a bad index and [`Error::Interpret`]
    /// if hayro panics on the page.
    pub fn page_text(&self, page: usize) -> Result<PageText, Error> {
        self.extract(page, &InterpreterCache::new())
    }

    /// Extracts the text of `pages` in order and hands each result to `f`,
    /// which can stop early by returning [`ControlFlow::Break`].
    ///
    /// Faster than calling [`page_text`](Self::page_text) per page, because
    /// fonts are parsed once for all pages. The next page is asked for only
    /// when the previous one is done, so several threads can draw their pages
    /// from one shared source.
    pub fn for_each_page_text(
        &self,
        pages: impl IntoIterator<Item = usize>,
        mut f: impl FnMut(usize, Result<PageText, Error>) -> ControlFlow<()>,
    ) {
        let mut cache = InterpreterCache::new();
        for page in pages {
            let result = self.extract(page, &cache);
            if matches!(result, Err(Error::Interpret { .. })) {
                // A panic may have left half-built entries behind.
                cache = InterpreterCache::new();
            }
            if f(page, result).is_break() {
                break;
            }
        }
    }

    /// Searches all pages and returns the matches with their page index.
    ///
    /// Pages that cannot be read are skipped. Meant for small documents and
    /// tests; a viewer should search page by page with
    /// [`for_each_page_text`](Self::for_each_page_text) so it can cancel.
    pub fn find_all(&self, query: &SearchQuery) -> Vec<(usize, SearchMatch)> {
        let mut out = Vec::new();
        self.for_each_page_text(0..self.page_count(), |page, text| {
            if let Ok(text) = text {
                out.extend(text.find(query).into_iter().map(|m| (page, m)));
            }
            ControlFlow::Continue(())
        });
        out
    }

    /// Returns the outline (bookmarks); empty if the document has none or hayro panics on it.
    pub fn outline(&self) -> Vec<OutlineItem> {
        catch(|| self.nav().outline()).unwrap_or_default()
    }

    /// Returns the label of every page, or `None` if the document defines none
    /// and the viewer should show plain page numbers; the same if hayro panics on them.
    pub fn page_labels(&self) -> Option<Vec<String>> {
        catch(|| self.nav().page_labels()).flatten()
    }

    /// Returns the link annotations of a page.
    ///
    /// # Errors
    ///
    /// Returns [`Error::PageOutOfRange`] for a bad index and [`Error::Interpret`]
    /// if hayro panics on the links.
    pub fn links(&self, page: usize) -> Result<Vec<Link>, Error> {
        self.check_page(page)?;
        catch(|| self.nav().links(page)).ok_or(Error::Interpret { page })
    }

    /// Returns what the document allows to those who have opened it with its password; everything
    /// if hayro panics on that part of it.
    ///
    /// Nothing here keeps to it: whoever prints or copies has to ask. This is quick unless the
    /// end of the file is damaged; then the whole file is looked through every time.
    pub fn permissions(&self) -> Permissions {
        let find = || Encryption::find(self.file.data(), self.pdf.xref());
        let Some(encryption) = catch(find).flatten() else {
            return Permissions::ALL;
        };
        let permissions = Permissions::of(&encryption);
        if permissions == Permissions::ALL {
            return permissions;
        }
        // In doubt it is not the password of the owner, and the bans hold.
        let is_owner = catch(|| encryption.is_owner_password(self.file.password()));
        if is_owner == Some(true) {
            Permissions::ALL
        } else {
            permissions
        }
    }

    /// Resolves a named destination, as used in `file.pdf#nameddest=…` links.
    pub fn named_destination(&self, name: &str) -> Option<Destination> {
        self.named_dests().get(name.as_bytes()).cloned()
    }

    fn named_dests(&self) -> &NamedDests {
        self.names.get_or_init(|| {
            let nav = Nav {
                names: None,
                ..self.nav_parts()
            };
            catch(|| nav.named_dests()).unwrap_or_default()
        })
    }

    fn nav(&self) -> Nav<'_, '_> {
        Nav {
            names: Some(self.named_dests()),
            ..self.nav_parts()
        }
    }

    fn nav_parts(&self) -> Nav<'_, '_> {
        Nav {
            xref: self.pdf.xref(),
            pages: self.pdf.pages(),
            page_index: &self.page_index,
            names: None,
        }
    }

    fn check_page(&self, page: usize) -> Result<(), Error> {
        let count = self.page_count();
        if page < count {
            Ok(())
        } else {
            Err(Error::PageOutOfRange { page, count })
        }
    }

    fn extract<'a>(&'a self, page: usize, cache: &InterpreterCache<'a>) -> Result<PageText, Error> {
        self.check_page(page)?;
        let p = &self.pdf.pages()[page];
        let (width, height) = p.render_dimensions();
        let (chars, runs) = catch(|| {
            let settings = InterpreterSettings {
                // Annotation appearances are form fields and stamps, not page text.
                render_content: RenderContent::PAGE,
                ..Default::default()
            };
            let bbox = KurboRect::new(0.0, 0.0, f64::from(width), f64::from(height));
            let mut ctx = Context::new(page_transform(p), bbox, cache, p.xref(), settings);
            let mut collector = Collector::default();
            interpret_page(p, &mut ctx, &mut collector);
            (collector.chars, collector.runs)
        })
        .ok_or(Error::Interpret { page })?;
        Ok(PageText::new(width, height, chars, runs))
    }
}

/// Runs `read` and returns `None` if hayro panics, which only broken files make it do.
///
/// The caller must not use caches again that `read` may have left half-built.
fn catch<T>(read: impl FnOnce() -> T) -> Option<T> {
    catch_unwind(AssertUnwindSafe(read)).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_panic_while_reading_becomes_nothing() {
        assert_eq!(catch(|| 1), Some(1));
        assert_eq!(catch(|| -> i32 { panic!("expected by this test") }), None);
    }

    #[test]
    fn document_can_move_between_threads() {
        fn assert_send_sync<T: Send + Sync>() {}
        assert_send_sync::<TextDocument>();
        assert_send_sync::<PageText>();
        assert_send_sync::<OutlineItem>();
    }
}
