//! Reading text and navigation of the open document, away from the UI thread.
//!
//! The renderer keeps its text to itself, so the document is parsed a second
//! time from the same bytes. That waits for the first request, because the
//! first page has to win the race at start.

use std::ops::ControlFlow;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::thread;

use blatt_text::{SearchQuery, SearchText, TextDocument, TextMatch};

use crate::document::{Message, Outbox};
use crate::labels::Labels;
use crate::outline::Outline;
use crate::search::PageResult;
use crate::texts::{self, PageTexts};

/// Everything for finding one's way around a document.
#[derive(Debug, Default)]
pub struct Navigation {
    pub outline: Outline,
    pub labels: Labels,
}

enum Request {
    Navigation,
    Search {
        id: u64,
        query: SearchQuery,
        start: u32,
    },
}

/// The thread that reads the text of one document; dropping this ends it.
pub struct TextReader {
    requests: Sender<Request>,
    /// Number of the latest search, 0 if none is wanted.
    latest: Arc<AtomicU64>,
    next: u64,
}

impl TextReader {
    /// Prepares reading `data`, the document opened as number `generation`.
    pub fn new(data: Arc<[u8]>, generation: u64, outbox: Outbox) -> Self {
        let (requests, rx) = mpsc::channel();
        let latest = Arc::new(AtomicU64::new(0));
        let reader = Reader {
            data,
            generation,
            outbox,
            latest: Arc::clone(&latest),
        };
        // Without the thread there is no outline and no search, but still a document to read.
        let _ = thread::Builder::new()
            .name("text".into())
            .spawn(move || reader.run(&rx));
        Self {
            requests,
            latest,
            next: 0,
        }
    }

    /// Asks for outline and page labels; they arrive as [`Message::Navigation`].
    pub fn read_navigation(&self) {
        let _ = self.requests.send(Request::Navigation);
    }

    /// Starts a search from page `start` on and ends the previous one.
    ///
    /// Returns its number. Every page is reported as [`Message::Searched`],
    /// with or without matches. Pages that an earlier search has read, even one
    /// that was ended, are not read again.
    pub fn search(&mut self, query: SearchQuery, start: u32) -> u64 {
        self.next += 1;
        let id = self.next;
        self.latest.store(id, Ordering::Relaxed);
        let _ = self.requests.send(Request::Search { id, query, start });
        id
    }

    /// Ends the current search.
    pub fn stop_search(&self) {
        self.latest.store(0, Ordering::Relaxed);
    }
}

impl Drop for TextReader {
    fn drop(&mut self) {
        self.stop_search();
    }
}

struct Reader {
    data: Arc<[u8]>,
    generation: u64,
    outbox: Outbox,
    latest: Arc<AtomicU64>,
}

impl Reader {
    fn run(self, requests: &Receiver<Request>) {
        let Ok(mut request) = requests.recv() else {
            return;
        };
        let Ok(doc) = TextDocument::open(Arc::clone(&self.data)) else {
            // The renderer has opened the same bytes with the same parser, so this
            // hardly happens. Pages without text describe it well enough.
            self.report_nothing(request, requests);
            return;
        };
        let texts = PageTexts::new(doc.page_count(), texts::LIMIT);
        loop {
            match request {
                Request::Navigation => {
                    self.outbox.send(Message::Navigation {
                        generation: self.generation,
                        navigation: Box::new(Navigation {
                            outline: Outline::new(doc.outline(), doc.page_count()),
                            labels: Labels::new(doc.page_labels()),
                        }),
                    });
                }
                Request::Search { id, query, start } => {
                    self.search(&doc, &texts, id, &query, start);
                }
            }
            let Ok(next) = requests.recv() else { return };
            request = next;
        }
    }

    fn report_nothing(&self, first: Request, requests: &Receiver<Request>) {
        for request in std::iter::once(first).chain(requests) {
            self.outbox.send(match request {
                Request::Navigation => Message::Navigation {
                    generation: self.generation,
                    navigation: Box::default(),
                },
                Request::Search { id, .. } => Message::Unsearchable {
                    generation: self.generation,
                    search: id,
                },
            });
        }
    }

    fn search(
        &self,
        doc: &TextDocument,
        texts: &PageTexts,
        id: u64,
        query: &SearchQuery,
        start: u32,
    ) {
        let count = doc.page_count();
        let is_wanted = || self.latest.load(Ordering::Relaxed) == id;
        let report = |page: usize, text: &SearchText| {
            is_wanted()
                && self.outbox.send(Message::Searched {
                    generation: self.generation,
                    search: id,
                    page: page as u32,
                    result: PageResult {
                        matches: text.find(query).map(TextMatch::rects).collect(),
                        has_text: text.has_words(),
                        is_garbled: text.is_mostly_unknown(),
                    },
                })
        };
        let taken = AtomicUsize::new(0);
        let work = || {
            let unread = std::iter::from_fn(|| {
                loop {
                    let nth = taken.fetch_add(1, Ordering::Relaxed);
                    if nth >= count || !is_wanted() {
                        return None;
                    }
                    let page = (start as usize + nth) % count;
                    let Some(text) = texts.get(page) else {
                        return Some(page);
                    };
                    if !report(page, text) {
                        return None;
                    }
                }
            });
            doc.for_each_page_text(unread, |page, text| {
                // A page that cannot be read has nothing to find.
                let text = text.map_or_else(|_| SearchText::default(), |t| SearchText::new(&t));
                let delivered = report(page, &text);
                // Even if this search has ended meanwhile: the next one is about to ask for it.
                texts.keep(page, text);
                if delivered {
                    ControlFlow::Continue(())
                } else {
                    ControlFlow::Break(())
                }
            });
        };
        thread::scope(|scope| {
            for _ in 1..search_threads().min(count) {
                let _ = thread::Builder::new()
                    .name("search".into())
                    .spawn_scoped(scope, work);
            }
            work();
        });
    }
}

/// Half of the hardware threads: a match is shown while the search goes on, and
/// its page has to render meanwhile. On six cores the window keeps its 120 frames.
fn search_threads() -> usize {
    let threads = thread::available_parallelism().map_or(4, usize::from);
    threads.div_ceil(2).clamp(1, 8)
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::*;
    use crate::document::{self, Inbox};

    /// Pages that show these texts.
    fn pdf(texts: &[&str]) -> Arc<[u8]> {
        let kids: String = (0..texts.len())
            .map(|i| format!("{} 0 R ", 4 + 2 * i))
            .collect();
        let mut objects = vec![
            "<< /Type /Catalog /Pages 2 0 R >>".to_owned(),
            format!(
                "<< /Type /Pages /Kids [{kids}] /Count {} /MediaBox [0 0 200 300] >>",
                texts.len()
            ),
            "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".into(),
        ];
        for (i, text) in texts.iter().enumerate() {
            objects.push(format!(
                "<< /Type /Page /Parent 2 0 R /Contents {} 0 R /Resources << /Font << /F 3 0 R >> >> >>",
                5 + 2 * i
            ));
            let content = format!("BT /F 12 Tf 20 200 Td ({text}) Tj ET");
            objects.push(format!(
                "<< /Length {} >>\nstream\n{content}\nendstream",
                content.len()
            ));
        }
        let mut out = String::from("%PDF-1.7\n");
        let mut offsets = Vec::new();
        for (i, body) in objects.iter().enumerate() {
            offsets.push(out.len());
            out.push_str(&format!("{} 0 obj\n{body}\nendobj\n", i + 1));
        }
        let (xref, size) = (out.len(), objects.len() + 1);
        out.push_str(&format!("xref\n0 {size}\n0000000000 65535 f \n"));
        for o in offsets {
            out.push_str(&format!("{o:010} 00000 n \n"));
        }
        out.push_str(&format!(
            "trailer\n<< /Size {size} /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n"
        ));
        Arc::from(out.into_bytes())
    }

    fn reader(data: Arc<[u8]>) -> (TextReader, Inbox) {
        let (outbox, inbox) = document::channel(|| {});
        (TextReader::new(data, 7, outbox), inbox)
    }

    fn query(text: &str) -> SearchQuery {
        SearchQuery::new(text).unwrap()
    }

    /// Collects the results of `search` until every page has been reported.
    fn results(inbox: &Inbox, search: u64, pages: usize) -> Vec<(u32, usize)> {
        let mut out = Vec::new();
        while out.len() < pages {
            match inbox.wait(Duration::from_secs(20)) {
                Some(Message::Searched {
                    generation: 7,
                    search: id,
                    page,
                    result,
                }) if id == search => out.push((page, result.matches.len())),
                Some(_) => {}
                None => panic!("the search stopped after {} pages", out.len()),
            }
        }
        out.sort_unstable();
        out
    }

    #[test]
    fn every_page_is_reported_once() {
        let (mut reader, inbox) = reader(pdf(&["one two", "nothing", "two two"]));
        let id = reader.search(query("TWO"), 1);
        assert_eq!(results(&inbox, id, 3), [(0, 1), (1, 0), (2, 2)]);
    }

    #[test]
    fn a_new_search_replaces_the_old_one() {
        let texts = vec!["word"; 300];
        let (mut reader, inbox) = reader(pdf(&texts));
        let old = reader.search(query("word"), 0);
        let new = reader.search(query("wor"), 0);
        assert_ne!(old, new);
        assert_eq!(results(&inbox, new, 300).len(), 300);
    }

    /// A reader that searches on the calling thread, with texts of its own.
    struct Bare {
        reader: Reader,
        doc: TextDocument,
        texts: PageTexts,
        inbox: Inbox,
    }

    impl Bare {
        fn new(pages: &[&str], limit: usize) -> Self {
            let data = pdf(pages);
            let (outbox, inbox) = document::channel(|| {});
            Self {
                doc: TextDocument::open(Arc::clone(&data)).unwrap(),
                reader: Reader {
                    data,
                    generation: 7,
                    outbox,
                    latest: Arc::default(),
                },
                texts: PageTexts::new(pages.len(), limit),
                inbox,
            }
        }

        /// Runs a search to its end and returns the results by page.
        fn search(&self, id: u64, text: &str) -> Vec<(u32, PageResult)> {
            self.reader.latest.store(id, Ordering::Relaxed);
            self.reader
                .search(&self.doc, &self.texts, id, &query(text), 1);
            self.results(id)
        }

        fn results(&self, wanted: u64) -> Vec<(u32, PageResult)> {
            let results = self.inbox.take().into_iter().filter_map(|m| match m {
                Message::Searched {
                    search,
                    page,
                    result,
                    ..
                } if search == wanted => Some((page, result)),
                _ => None,
            });
            let mut out: Vec<_> = results.collect();
            out.sort_unstable_by_key(|(page, _)| *page);
            out
        }

        fn kept(&self) -> Vec<usize> {
            let pages = 0..self.doc.page_count();
            pages.filter(|&p| self.texts.get(p).is_some()).collect()
        }
    }

    #[test]
    fn a_page_is_read_only_once() {
        let bare = Bare::new(&["one", "two", "three"], texts::LIMIT);
        let other = TextDocument::open(pdf(&["planted"])).unwrap();
        let planted = SearchText::new(&other.page_text(0).unwrap());
        bare.texts.keep(1, planted);
        let hits = |id, text| -> Vec<usize> {
            let results = bare.search(id, text);
            results.iter().map(|(_, r)| r.matches.len()).collect()
        };
        assert_eq!(hits(1, "planted"), [0, 1, 0], "page 1 was read again");
        assert_eq!(hits(2, "two"), [0, 0, 0], "page 1 was read again");
        assert_eq!(hits(3, "e"), [1, 1, 2]);
        assert_eq!(bare.kept(), [0, 1, 2]);
    }

    #[test]
    fn kept_pages_give_the_same_results() {
        let bare = Bare::new(&["word", "", "a word and a word"], texts::LIMIT);
        let read = bare.search(1, "word");
        assert_eq!(read.len(), 3);
        assert!(read[0].1.has_text && !read[1].1.has_text);
        assert_eq!(bare.search(2, "word"), read);
    }

    #[test]
    fn an_ended_search_keeps_what_it_has_read() {
        let bare = Bare::new(&["word"; 300], texts::LIMIT);
        bare.reader.latest.store(1, Ordering::Relaxed);
        let reported = thread::scope(|scope| {
            let search = || {
                bare.reader
                    .search(&bare.doc, &bare.texts, 1, &query("w"), 0);
            };
            scope.spawn(search);
            let first = bare.inbox.wait(Duration::from_secs(20));
            bare.reader.latest.store(2, Ordering::Relaxed);
            let Some(Message::Searched { page, .. }) = first else {
                panic!("expected a result");
            };
            page
        });
        let mut reported = vec![reported as usize];
        reported.extend(bare.results(1).iter().map(|(page, _)| *page as usize));
        let kept = bare.kept();
        assert!(reported.iter().all(|page| kept.contains(page)));
        assert_eq!(bare.search(3, "word").len(), 300);
        assert_eq!(bare.kept().len(), 300);
    }

    #[test]
    fn pages_beyond_the_limit_are_searched_all_the_same() {
        let page = TextDocument::open(pdf(&["word"])).unwrap().page_text(0);
        let size = SearchText::new(&page.unwrap()).size();
        let bare = Bare::new(&["word"; 20], 3 * size);
        for id in 1..=3 {
            let results = bare.search(id, "word");
            assert_eq!(results.len(), 20);
            assert!(results.iter().all(|(_, r)| r.matches.len() == 1));
            assert_eq!(bare.kept().len(), 3);
        }
    }

    #[test]
    fn dropping_the_reader_ends_its_thread_and_frees_the_texts_there() {
        let texts = vec!["word"; 300];
        let (mut reader, inbox) = reader(pdf(&texts));
        let id = reader.search(query("word"), 0);
        results(&inbox, id, 300);
        reader.search(query("or"), 0);
        drop(reader);
        // The channel ends once the last thread has dropped its sender, which it
        // does after everything else.
        while inbox.wait(Duration::from_secs(20)).is_some() {}
        assert!(inbox.is_closed());
    }

    #[test]
    fn a_document_without_navigation_says_so() {
        let (reader, inbox) = reader(pdf(&["x"]));
        reader.read_navigation();
        let Some(Message::Navigation {
            generation: 7,
            navigation,
        }) = inbox.wait(Duration::from_secs(20))
        else {
            panic!("expected the navigation");
        };
        assert!(navigation.outline.len() == 0 && navigation.labels.is_plain());
    }

    #[test]
    fn unreadable_documents_answer_too() {
        let (mut reader, inbox) = reader(Arc::from(&b"not a PDF"[..]));
        let id = reader.search(query("x"), 0);
        let answer = inbox.wait(Duration::from_secs(20));
        assert!(matches!(answer, Some(Message::Unsearchable { search, .. }) if search == id));
    }
}
