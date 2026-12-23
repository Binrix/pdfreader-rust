//! The text and the links of the pages in view, read ahead so that they are there when the
//! mouse gets to them.
//!
//! One page takes up to a megabyte, a thousand times as much as a click
//! needs. So only the pages around the view are kept, and copying reads the
//! others again.

use std::collections::BTreeMap;
use std::iter;
use std::ops::{ControlFlow, Range, RangeInclusive};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::thread;
use std::time::Duration;

use blatt_text::SelectableText;

use crate::document::{Message, Outbox};
use crate::links::PageLinks;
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

/// The pages that have arrived; the ones in view and as many around them as fit.
pub struct PageCache {
    pages: BTreeMap<u32, Page>,
    /// Bytes taken.
    size: usize,
    limit: usize,
}

impl PageCache {
    /// Makes room for `limit` bytes of text and links.
    pub fn new(limit: usize) -> Self {
        Self {
            pages: BTreeMap::new(),
            size: 0,
            limit,
        }
    }

    /// Returns the text of a page if it is there.
    pub fn get(&self, page: u32) -> Option<&Arc<SelectableText>> {
        self.pages.get(&page).map(|p| &p.text)
    }

    /// Returns the links of a page if they are there, which they are together with its text.
    pub fn links(&self, page: u32) -> Option<&PageLinks> {
        self.pages.get(&page).map(|p| &p.links)
    }

    /// Returns the text of all pages that are there in `range`.
    pub fn in_range(
        &self,
        range: RangeInclusive<u32>,
    ) -> impl Iterator<Item = (u32, Arc<SelectableText>)> {
        let pages = self.pages.range(range);
        pages.map(|(&number, page)| (number, Arc::clone(&page.text)))
    }

    /// Keeps the text and the links of a page.
    ///
    /// If there are too many, the pages farthest from those `in_view` go, but
    /// never these and never the new one: somebody has asked for it.
    pub fn insert(
        &mut self,
        page: u32,
        text: Arc<SelectableText>,
        links: PageLinks,
        in_view: Range<u32>,
    ) {
        let new = Page { text, links };
        self.size += new.size();
        if let Some(old) = self.pages.insert(page, new) {
            self.size -= old.size();
        }
        let distance = |page: u32| {
            let after = (page + 1).saturating_sub(in_view.end);
            in_view.start.saturating_sub(page).max(after)
        };
        while self.size > self.limit {
            let others = self.pages.keys().copied().filter(|&p| p != page);
            let farthest = others.max_by_key(|&p| distance(p));
            let Some(farthest) = farthest.filter(|&p| distance(p) > 0) else {
                return;
            };
            if let Some(old) = self.pages.remove(&farthest) {
                self.size -= old.size();
            }
        }
    }

    /// Returns whether there is room for pages that are not in view.
    pub fn has_room(&self) -> bool {
        self.size < self.limit / 2
    }

    /// Returns the memory taken, in bytes.
    #[cfg(test)]
    fn size(&self) -> usize {
        self.size
    }
}

/// The thread that reads the pages somebody wants to select on; dropping this ends it.
pub struct PageReader(Arc<Shared>);

#[derive(Default)]
struct Shared {
    state: Mutex<State>,
    changed: Condvar,
}

#[derive(Default)]
struct State {
    /// Pages to read, the next one last.
    wanted: Vec<u32>,
    /// Pages that are being read or on their way to the UI thread.
    under_way: Vec<u32>,
    is_closed: bool,
}

impl Shared {
    fn lock(&self) -> MutexGuard<'_, State> {
        // No code that can panic runs while the lock is held.
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Waits for the next page to read; `None` after `patience`, or once nobody wants any more.
    fn next(&self, patience: Option<Duration>) -> Option<u32> {
        let mut state = self.lock();
        loop {
            if state.is_closed {
                return None;
            }
            if let Some(page) = state.wanted.pop() {
                state.under_way.push(page);
                return Some(page);
            }
            state = match patience {
                None => self
                    .changed
                    .wait(state)
                    .unwrap_or_else(PoisonError::into_inner),
                Some(time) => {
                    let waited = self.changed.wait_timeout(state, time);
                    let (state, timeout) = waited.unwrap_or_else(PoisonError::into_inner);
                    if timeout.timed_out() && state.wanted.is_empty() {
                        return None;
                    }
                    state
                }
            };
        }
    }
}

impl PageReader {
    /// Prepares reading `source`; the document is opened with the first page.
    pub fn new(source: Arc<Source>, generation: u64, outbox: Outbox) -> Self {
        let shared = Arc::new(Shared::default());
        let reader = Arc::clone(&shared);
        // Without the thread nothing can be selected, but the document can still be read.
        let _ = thread::Builder::new()
            .name("page text".into())
            .spawn(move || read(&reader, &source, generation, &outbox));
        Self(shared)
    }

    /// Asks for the text of `pages`, the most urgent first, instead of what was asked for before.
    ///
    /// Each page arrives as [`Message::PageText`].
    pub fn want(&self, pages: &[u32]) {
        let mut state = self.0.lock();
        state.wanted.clear();
        let State {
            wanted, under_way, ..
        } = &mut *state;
        wanted.extend(pages.iter().rev().filter(|page| !under_way.contains(page)));
        if !state.wanted.is_empty() {
            self.0.changed.notify_one();
        }
    }

    /// Notes that the UI thread has got the text of `page`, which can be asked for again.
    pub fn arrived(&self, page: u32) {
        self.0.lock().under_way.retain(|&p| p != page);
    }
}

impl Drop for PageReader {
    fn drop(&mut self) {
        self.0.lock().is_closed = true;
        self.0.changed.notify_one();
    }
}

fn read(shared: &Shared, source: &Source, generation: u64, outbox: &Outbox) {
    let deliver = |page: u32, text: SelectableText, links: PageLinks| {
        outbox.send(Message::PageText {
            generation,
            page,
            text: Arc::new(text),
            links,
        })
    };
    while let Some(first) = shared.next(None) {
        let Some(doc) = source.document() else {
            // Without text there is nothing to select, and no reason to ask again.
            deliver(first, SelectableText::default(), PageLinks::default());
            continue;
        };
        let more = iter::from_fn(|| shared.next(Some(KEEP_FONTS)));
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
    use super::*;
    use crate::document::{self, Inbox};

    /// Pages of 200 × 300 points that show these lines, 20 points apart from y = 100 on.
    pub fn pdf(pages: &[impl AsRef<str>]) -> Arc<[u8]> {
        blatt_testkit::pdf::document(pages.iter().map(|text| {
            let lines = text.as_ref().lines();
            let shown: String = lines.map(|line| format!("({line}) Tj T* ")).collect();
            let content = format!("BT /F 12 Tf 20 TL 20 200 Td {shown} ET");
            ("/MediaBox [0 0 200 300]", content)
        }))
    }

    pub fn source(pages: &[impl AsRef<str>]) -> Arc<Source> {
        Arc::new(Source::new(pdf(pages)))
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
    fn a_page_is_read_once_until_it_has_arrived() {
        let shared = Shared::default();
        let reader = PageReader(Arc::new(shared));
        let taken = || reader.0.next(Some(Duration::ZERO));
        reader.want(&[4, 5]);
        assert_eq!(taken(), Some(4));
        // The view asks again with every frame.
        reader.want(&[4, 5]);
        reader.want(&[4, 6]);
        assert_eq!((taken(), taken()), (Some(6), None));
        reader.arrived(4);
        reader.want(&[4, 6]);
        assert_eq!((taken(), taken()), (Some(4), None));
    }

    #[test]
    fn broken_documents_answer_with_empty_pages() {
        let broken = Source::new(Arc::from(&b"not a PDF"[..]));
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

    fn insert(cache: &mut PageCache, page: u32, in_view: Range<u32>) {
        let text = Arc::new(SelectableText::default());
        cache.insert(page, text, PageLinks::default(), in_view);
    }

    #[test]
    fn links_come_with_the_text_and_count_as_memory() {
        let link = "/MediaBox [0 0 200 300] /Annots [<< /Subtype /Link /Rect [20 200 180 220] \
                    /A << /S /URI /URI (https://example.org/) >> >>]";
        let data = blatt_testkit::pdf::one_page(link, "BT /F 12 Tf 20 200 Td (text) Tj ET");
        let (reader, inbox) = reader(Arc::new(Source::new(data)));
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
        assert_eq!(cache.links(0).unwrap().at(at), Some(0));
        assert!(cache.get(0).unwrap().has_text_at(at));
        assert!(cache.links(1).is_none());
    }

    #[test]
    fn pages_far_from_the_view_go_first() {
        let text = SelectableText::default();
        let mut cache = PageCache::new(3 * text.size());
        for page in [10, 11, 12] {
            insert(&mut cache, page, 10..12);
        }
        insert(&mut cache, 9, 9..11);
        let kept = |cache: &PageCache| cache.pages.keys().copied().collect::<Vec<_>>();
        assert_eq!(kept(&cache), [9, 10, 11]);
        insert(&mut cache, 500, 499..502);
        assert_eq!(kept(&cache), [10, 11, 500]);
        assert_eq!(cache.size(), 3 * text.size());
        insert(&mut cache, 500, 499..502);
        assert_eq!(cache.size(), 3 * text.size());
    }

    #[test]
    fn pages_in_view_stay_even_past_the_limit() {
        let mut cache = PageCache::new(0);
        for page in 0..4 {
            insert(&mut cache, page, 0..4);
        }
        assert_eq!(cache.pages.len(), 4);
        insert(&mut cache, 4, 3..5);
        let kept = |cache: &PageCache| cache.pages.keys().copied().collect::<Vec<_>>();
        assert_eq!(kept(&cache), [3, 4]);
        // The page where a selection begins, out of view before its text was there.
        insert(&mut cache, 90, 3..5);
        assert_eq!(kept(&cache), [3, 4, 90]);
        assert!(!cache.has_room() && PageCache::new(LIMIT).has_room());
    }
}
