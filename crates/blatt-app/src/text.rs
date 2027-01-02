//! Reading text and navigation of the open document, away from the UI thread.
//!
//! The renderer keeps its text to itself, so the document is parsed a second
//! time from the same bytes. That waits for the first request, because the
//! first page has to win the race at start.
//!
//! This thread is busy while a search goes on. The text that the user selects
//! is read by others, see [`page_texts`](crate::page_texts) and [`copy`](crate::copy).

use std::ops::ControlFlow;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, OnceLock};
use std::thread;

use blatt_pdf::{Existing, Form};
use blatt_text::{PdfFile, Permissions, SearchQuery, SearchText, TextDocument, TextMatch};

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
    /// The markings and notes of each page.
    pub annotations: Vec<Vec<Existing>>,
    /// The fields of the form, without what it takes to draw them.
    pub form: Arc<Form>,
}

/// The document as all threads see it that read its text.
pub struct Source {
    file: PdfFile,
    doc: OnceLock<Option<TextDocument>>,
}

impl Source {
    /// Prepares reading `file`.
    pub fn new(file: PdfFile) -> Self {
        Self {
            file,
            doc: OnceLock::new(),
        }
    }

    /// Returns the file as it was opened, with the password that has opened it.
    pub fn file(&self) -> &PdfFile {
        &self.file
    }

    /// Returns the document, or `None` if it is broken. The first call parses it.
    pub fn document(&self) -> Option<&TextDocument> {
        let open = || TextDocument::open(&self.file).ok();
        self.doc.get_or_init(open).as_ref()
    }

    /// Returns what the document allows to whoever has this password, a broken one everything.
    /// Takes as long as
    /// [`document`](Self::document), so this is nothing for the UI thread.
    pub fn permissions(&self) -> Permissions {
        self.document()
            .map_or(Permissions::ALL, TextDocument::permissions)
    }
}

enum Request {
    Navigation,
    Search {
        id: u64,
        query: SearchQuery,
        /// The pages of the file in the order in which they are to be searched.
        pages: Vec<u32>,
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
    /// Prepares reading `source`, the document opened as number `generation`.
    pub fn new(source: Arc<Source>, generation: u64, outbox: Outbox) -> Self {
        let (requests, rx) = mpsc::channel();
        let latest = Arc::new(AtomicU64::new(0));
        let reader = Reader {
            source,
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

    /// Asks for outline, page labels and annotations; they arrive as [`Message::Navigation`].
    pub fn read_navigation(&self) {
        let _ = self.requests.send(Request::Navigation);
    }

    /// Starts a search through these `pages` of the file, in this order, and ends the previous
    /// one.
    ///
    /// Returns its number. Every page is reported as [`Message::Searched`],
    /// with or without matches. Pages that an earlier search has read, even one
    /// that was ended, are not read again.
    pub fn search(&mut self, query: SearchQuery, pages: Vec<u32>) -> u64 {
        self.next += 1;
        let id = self.next;
        self.latest.store(id, Ordering::Relaxed);
        let _ = self.requests.send(Request::Search { id, query, pages });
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
    source: Arc<Source>,
    generation: u64,
    outbox: Outbox,
    latest: Arc<AtomicU64>,
}

impl Reader {
    fn run(self, requests: &Receiver<Request>) {
        let Ok(mut request) = requests.recv() else {
            return;
        };
        let Some(doc) = self.source.document() else {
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
                            annotations: (0..doc.page_count())
                                .map(|page| blatt_pdf::annotations(doc.pdf(), page))
                                .collect(),
                            form: Arc::new(blatt_pdf::form(doc.pdf(), false)),
                        }),
                    });
                }
                Request::Search { id, query, pages } => {
                    self.search(doc, &texts, id, &query, &pages);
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
        pages: &[u32],
    ) {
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
                    let page = *pages.get(nth).filter(|_| is_wanted())? as usize;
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
            for _ in 1..search_threads().min(pages.len()) {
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
pub fn search_threads() -> usize {
    let threads = thread::available_parallelism().map_or(4, usize::from);
    threads.div_ceil(2).clamp(1, 8)
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::*;
    use crate::document::{self, Inbox};

    /// Pages that show these texts.
    fn pdf(texts: &[&str]) -> PdfFile {
        let pages = texts.iter().map(|text| {
            let content = format!("BT /F 12 Tf 20 200 Td ({text}) Tj ET");
            ("/MediaBox [0 0 200 300]", content)
        });
        PdfFile::new(blatt_testkit::pdf::document(pages))
    }

    fn reader(file: PdfFile) -> (TextReader, Inbox) {
        let (outbox, inbox) = document::channel(|| {});
        (
            TextReader::new(Arc::new(Source::new(file)), 7, outbox),
            inbox,
        )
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
        let id = reader.search(query("TWO"), vec![1, 2, 0]);
        assert_eq!(results(&inbox, id, 3), [(0, 1), (1, 0), (2, 2)]);
    }

    #[test]
    fn a_document_that_forbids_everything_can_be_searched() {
        let page = ("/MediaBox [0 0 200 300]", "BT /F 12 Tf (a word) Tj ET");
        let file = PdfFile::new(blatt_testkit::pdf::protected(-4 - 4 - 16, [page]));
        let permissions = Source::new(file.clone()).permissions();
        assert!(!permissions.print && !permissions.copy);
        let (mut reader, inbox) = reader(file);
        let id = reader.search(query("word"), vec![0]);
        assert_eq!(results(&inbox, id, 1), [(0, 1)]);
    }

    #[test]
    fn a_locked_document_can_be_searched_with_its_password() {
        use blatt_testkit::locked;

        for (_, data) in locked::FILES {
            let file = PdfFile::new(data).with_password(locked::USER);
            let (mut reader, inbox) = reader(file);
            let id = reader.search(query("tür"), vec![0, 1]);
            assert_eq!(results(&inbox, id, 2), [(0, 1), (1, 0)]);
            reader.read_navigation();
            let Some(Message::Navigation { navigation, .. }) = inbox.wait(Duration::from_secs(20))
            else {
                panic!("expected the navigation");
            };
            assert_eq!(navigation.outline.len(), 1);
            assert!(!navigation.labels.is_plain());
        }
    }

    #[test]
    fn a_new_search_replaces_the_old_one() {
        let texts = vec!["word"; 300];
        let (mut reader, inbox) = reader(pdf(&texts));
        let old = reader.search(query("word"), (0..300).collect());
        let new = reader.search(query("wor"), (0..300).collect());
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
            let file = pdf(pages);
            let (outbox, inbox) = document::channel(|| {});
            Self {
                doc: TextDocument::open(&file).unwrap(),
                reader: Reader {
                    source: Arc::new(Source::new(file)),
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
            let pages = self.pages();
            self.reader
                .search(&self.doc, &self.texts, id, &query(text), &pages);
            self.results(id)
        }

        fn pages(&self) -> Vec<u32> {
            (0..self.doc.page_count() as u32).rev().collect()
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
        let other = TextDocument::open(&pdf(&["planted"])).unwrap();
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
            let pages = bare.pages();
            let (reader, doc, texts) = (&bare.reader, &bare.doc, &bare.texts);
            let search = move || reader.search(doc, texts, 1, &query("w"), &pages);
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
        let page = TextDocument::open(&pdf(&["word"])).unwrap().page_text(0);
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
        let id = reader.search(query("word"), (0..300).collect());
        results(&inbox, id, 300);
        reader.search(query("or"), (0..300).collect());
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
        let (mut reader, inbox) = reader(PdfFile::new(*b"not a PDF"));
        let id = reader.search(query("x"), vec![0]);
        let answer = inbox.wait(Duration::from_secs(20));
        assert!(matches!(answer, Some(Message::Unsearchable { search, .. }) if search == id));
    }
}
