//! The text and the links of the pages in view, read ahead so that they are there when the
//! mouse gets to them.
//!
//! One page takes up to a megabyte, a thousand times as much as a click
//! needs. So only the pages around the view are kept, and copying reads the
//! others again.

use std::iter;
use std::ops::{ControlFlow, Range, RangeInclusive};
use std::sync::Arc;
use std::thread;
use std::time::Duration;

use blatt_text::SelectableText;

use crate::document::{Message, Outbox};
use crate::links::PageLinks;
use crate::near_pages::NearPages;
use crate::page_map::Moves;
use crate::requests::Requests;
use crate::text::Source;

/// Memory for the text of the pages around the view, about 35 of the densest
/// pages of a printed budget. That is more than fit on a screen at the smallest zoom.
pub const LIMIT: usize = 16 << 20;
/// How long the thread keeps the fonts of the document after the last page.
const KEEP_FONTS: Duration = Duration::from_secs(5);

/// What has been read of a page.
struct Page {
    text: Arc<SelectableText>,
    links: PageLinks,
}

impl Page {
    fn size(&self) -> usize {
        self.text.size() + self.links.size()
    }
}

/// The pages that have arrived, by their places in the window; the ones in view and as many
/// around them as fit.
pub struct PageCache(NearPages<Page>);

impl PageCache {
    /// Makes room for `limit` bytes of text and links.
    pub fn new(limit: usize) -> Self {
        Self(NearPages::new(limit))
    }

    /// Returns the text of a page if it is there.
    pub fn get(&self, page: u32) -> Option<&Arc<SelectableText>> {
        self.0.get(page).map(|p| &p.text)
    }

    /// Returns the links of a page if they are there, which they are together with its text.
    pub fn links(&self, page: u32) -> Option<&PageLinks> {
        self.0.get(page).map(|p| &p.links)
    }

    /// Returns the text of all pages that are there in `range`.
    pub fn in_range(
        &self,
        range: RangeInclusive<u32>,
    ) -> impl Iterator<Item = (u32, Arc<SelectableText>)> {
        let pages = self.0.in_range(range);
        pages.map(|(number, page)| (number, Arc::clone(&page.text)))
    }

    /// Keeps the text and the links of a page, see [`NearPages::insert`].
    pub fn insert(
        &mut self,
        page: u32,
        text: Arc<SelectableText>,
        links: PageLinks,
        in_view: Range<u32>,
    ) {
        let new = Page { text, links };
        let size = new.size();
        self.0.insert(page, new, size, in_view);
    }

    /// Goes along with the pages, see [`NearPages::rearrange`].
    pub fn rearrange(&mut self, moves: &Moves) {
        self.0.rearrange(moves);
    }

    /// Returns whether there is room for pages that are not in view.
    pub fn has_room(&self) -> bool {
        self.0.has_room()
    }

    /// Returns the memory taken, in bytes.
    #[cfg(test)]
    fn size(&self) -> usize {
        self.0.size()
    }
}

/// The thread that reads the pages somebody wants to select on; dropping this ends it.
pub struct PageReader(Arc<Requests<u32>>);

impl PageReader {
    /// Prepares reading `source`; the document is opened with the first page.
    pub fn new(source: Arc<Source>, generation: u64, outbox: Outbox) -> Self {
        let requests = Arc::new(Requests::default());
        let reader = Arc::clone(&requests);
        // Without the thread nothing can be selected, but the document can still be read.
        let _ = thread::Builder::new()
            .name("page text".into())
            .spawn(move || read(&reader, &source, generation, &outbox));
        Self(requests)
    }

    /// Asks for the text of these `pages` of the file, the most urgent first, instead of what was
    /// asked for before.
    ///
    /// Each page arrives as [`Message::PageText`].
    pub fn want(&self, pages: &[u32]) {
        self.0.replace(pages);
    }

    /// Notes that the UI thread has got the text of this `page` of the file, which can be asked
    /// for again.
    pub fn arrived(&self, page: u32) {
        self.0.arrived(|&other| other == page);
    }
}

impl Drop for PageReader {
    fn drop(&mut self) {
        self.0.close();
    }
}

fn read(requests: &Requests<u32>, source: &Source, generation: u64, outbox: &Outbox) {
    let deliver = |page: u32, text: SelectableText, links: PageLinks| {
        outbox.send(Message::PageText {
            generation,
            page,
            text: Arc::new(text),
            links,
        })
    };
    while let Some(first) = requests.next(None) {
        let Some(doc) = source.document() else {
            // Without text there is nothing to select, and no reason to ask again.
            deliver(first, SelectableText::default(), PageLinks::default());
            continue;
        };
        let more = iter::from_fn(|| requests.next(Some(KEEP_FONTS)));
        let pages = iter::once(first).chain(more).map(|page| page as usize);
        doc.for_each_page_text(pages, |page, text| {
            let text = SelectableText::new(text.unwrap_or_default());
            let links = doc.links(page).unwrap_or_default();
            let links = PageLinks::new(links, doc.page_count());
            if deliver(page as u32, text, links) {
                ControlFlow::Continue(())
            } else {
                ControlFlow::Break(())
            }
        });
    }
}

#[cfg(test)]
pub mod tests {
    use blatt_text::PdfFile;

    use super::*;
    use crate::document::{self, Inbox};

    /// Pages of 200 × 300 points that show these lines, 20 points apart from y = 100 on.
    fn written(pages: &[impl AsRef<str>]) -> impl Iterator<Item = (&'static str, String)> {
        pages.iter().map(|text| {
            let lines = text.as_ref().lines();
            let shown: String = lines.map(|line| format!("({line}) Tj T* ")).collect();
            let content = format!("BT /F 12 Tf 20 TL 20 200 Td {shown} ET");
            ("/MediaBox [0 0 200 300]", content)
        })
    }

    pub fn source(pages: &[impl AsRef<str>]) -> Arc<Source> {
        let data = blatt_testkit::pdf::document(written(pages));
        Arc::new(Source::new(PdfFile::new(data)))
    }

    /// The same as [`source`] with these flags that tell what the document allows.
    pub fn protected_source(permissions: i64, pages: &[impl AsRef<str>]) -> Arc<Source> {
        let data = blatt_testkit::pdf::protected(permissions, written(pages));
        Arc::new(Source::new(PdfFile::new(data)))
    }

    /// A file for each kind of encryption, opened with `password`.
    pub fn locked_sources(password: &str) -> impl Iterator<Item = Arc<Source>> {
        let files = blatt_testkit::locked::FILES.into_iter();
        files.map(move |(_, data)| {
            let file = PdfFile::new(data).with_password(password);
            Arc::new(Source::new(file))
        })
    }

    /// The texts of a document that has been read completely.
    pub fn cache(pages: &[&str]) -> PageCache {
        let mut out = PageCache::new(LIMIT);
        let count = pages.len() as u32;
        if count > 0 {
            let source = source(pages);
            for page in 0..count {
                let text = source.document().unwrap().page_text(page as usize);
                let text = SelectableText::new(text.unwrap());
                out.insert(page, Arc::new(text), PageLinks::default(), 0..count);
            }
        }
        out
    }

    fn reader(source: Arc<Source>) -> (PageReader, Inbox) {
        let (outbox, inbox) = document::channel(|| {});
        (PageReader::new(source, 7, outbox), inbox)
    }

    fn next(inbox: &Inbox) -> (u32, String) {
        match inbox.wait(Duration::from_secs(20)) {
            Some(Message::PageText {
                generation: 7,
                page,
                text,
                ..
            }) => (page, text.excerpt(0..usize::MAX).text),
            _ => panic!("expected the text of a page"),
        }
    }

    #[test]
    fn wanted_pages_arrive_in_order() {
        let (reader, inbox) = reader(source(&["one", "two", "three"]));
        reader.want(&[2, 0]);
        assert_eq!(next(&inbox), (2, "three".into()));
        assert_eq!(next(&inbox), (0, "one".into()));
    }

    #[test]
    fn broken_documents_answer_with_empty_pages() {
        let broken = Source::new(PdfFile::new(*b"not a PDF"));
        let (reader, inbox) = reader(Arc::new(broken));
        reader.want(&[0]);
        assert_eq!(next(&inbox), (0, String::new()));
    }

    #[test]
    fn dropping_the_reader_ends_its_thread() {
        let (reader, inbox) = reader(source(&["one"]));
        reader.want(&[0]);
        next(&inbox);
        drop(reader);
        while inbox.wait(Duration::from_secs(20)).is_some() {}
        assert!(inbox.is_closed());
    }

    #[test]
    fn links_come_with_the_text_and_count_as_memory() {
        let link = "/MediaBox [0 0 200 300] /Annots [<< /Subtype /Link /Rect [20 200 180 220] \
                    /A << /S /URI /URI (https://example.org/) >> >>]";
        let data = blatt_testkit::pdf::one_page(link, "BT /F 12 Tf 20 200 Td (text) Tj ET");
        let (reader, inbox) = reader(Arc::new(Source::new(PdfFile::new(data))));
        reader.want(&[0]);
        let Some(Message::PageText { text, links, .. }) = inbox.wait(Duration::from_secs(20))
        else {
            panic!("expected a page");
        };
        let mut cache = PageCache::new(LIMIT);
        let size = text.size();
        cache.insert(0, text, links, 0..1);
        assert!(cache.size() > size);
        let at = blatt_text::Point { x: 30.0, y: 97.0 };
        assert_eq!(cache.links(0).unwrap().at(at, |_| true), Some(0));
        assert!(cache.get(0).unwrap().has_text_at(at));
        assert!(cache.links(1).is_none());
    }
}
