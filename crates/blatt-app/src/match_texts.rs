//! The text around the matches in the list, read when their rows come into view.
//!
//! The text that a search keeps is folded, so it does not know what the page looks like.
//! Keeping the original as well would make every first search slower and take more memory,
//! though most pages never come into view. So the pages of the visible rows are read again.

use std::cell::RefCell;
use std::iter;
use std::ops::ControlFlow;
use std::sync::Arc;
use std::thread;
use std::time::Duration;

use blatt_text::{MatchedText, SearchQuery};

use crate::document::{Message, Outbox};
use crate::requests::Requests;
use crate::text::Source;

/// Threads that read. A rare word has each of its matches on another page, and one thread
/// would fill the list too slowly.
const THREADS: usize = 3;
/// How long the threads keep the fonts of the document after the last page.
const KEEP_FONTS: Duration = Duration::from_secs(5);

/// A page to read for a search.
#[derive(Debug, Clone, PartialEq)]
struct Request {
    search: u64,
    page: u32,
    query: Arc<SearchQuery>,
}

/// The threads that read the text of rows in view; dropping this ends them.
pub struct MatchReader {
    requests: Arc<Requests<Request>>,
    /// The current search, with the number that its results have.
    search: Option<(u64, Arc<SearchQuery>)>,
    /// What the threads need to know, until they run.
    idle: Option<(Arc<Source>, Outbox)>,
    generation: u64,
}

impl MatchReader {
    /// Prepares reading `source`, the document opened as number `generation`.
    pub fn new(source: Arc<Source>, generation: u64, outbox: Outbox) -> Self {
        Self {
            requests: Arc::default(),
            search: None,
            idle: Some((source, outbox)),
            generation,
        }
    }

    /// Belongs to the search number `id` from now on.
    pub fn begin(&mut self, id: u64, query: SearchQuery) {
        self.requests.replace(&[]);
        self.search = Some((id, Arc::new(query)));
    }

    /// Asks for the text of these `pages` of the file, the most urgent first, instead of what was
    /// asked for before.
    ///
    /// Each page arrives as [`Message::MatchedText`].
    pub fn want(&mut self, pages: &[u32]) {
        let Some((search, query)) = &self.search else {
            return;
        };
        let request = |&page: &u32| Request {
            search: *search,
            page,
            query: Arc::clone(query),
        };
        let wanted: Vec<Request> = pages.iter().map(request).collect();
        self.requests.replace(&wanted);
        if !wanted.is_empty()
            && let Some((source, outbox)) = self.idle.take()
        {
            self.start(&source, &outbox);
        }
    }

    /// Notes that the UI thread has got the text of this `page` of the file for a search.
    pub fn arrived(&self, search: u64, page: u32) {
        let is_meant = |r: &Request| (r.search, r.page) == (search, page);
        self.requests.arrived(is_meant);
    }

    /// Starts the threads, which most documents never need.
    fn start(&self, source: &Arc<Source>, outbox: &Outbox) {
        for _ in 0..THREADS {
            let (requests, source) = (Arc::clone(&self.requests), Arc::clone(source));
            let (generation, outbox) = (self.generation, outbox.clone());
            // Without the threads the list still shows the pages.
            let _ = thread::Builder::new()
                .name("match text".into())
                .spawn(move || read(&requests, &source, generation, &outbox));
        }
    }
}

impl Drop for MatchReader {
    fn drop(&mut self) {
        self.requests.close();
    }
}

fn read(requests: &Requests<Request>, source: &Source, generation: u64, outbox: &Outbox) {
    let deliver = |request: &Request, text: MatchedText| {
        outbox.send(Message::MatchedText {
            generation,
            search: request.search,
            page: request.page,
            text,
        })
    };
    while let Some(first) = requests.next(None) {
        let Some(doc) = source.document() else {
            deliver(&first, MatchedText::default());
            continue;
        };
        let current = RefCell::new(None);
        let more = iter::from_fn(|| requests.next(Some(KEEP_FONTS)));
        let pages = iter::once(first).chain(more).map(|request| {
            let page = request.page as usize;
            *current.borrow_mut() = Some(request);
            page
        });
        doc.for_each_page_text(pages, |_, text| {
            let Some(request) = current.borrow_mut().take() else {
                return ControlFlow::Continue(());
            };
            // A page that cannot be read now could not be searched either.
            let text = text.map_or_else(|_| MatchedText::default(), |t| t.matched(&request.query));
            if deliver(&request, text) {
                ControlFlow::Continue(())
            } else {
                ControlFlow::Break(())
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::document::{self, Inbox};
    use crate::page_texts::tests::source;

    fn reader(pages: &[&str]) -> (MatchReader, Inbox) {
        let (outbox, inbox) = document::channel(|| {});
        (MatchReader::new(source(pages), 7, outbox), inbox)
    }

    fn query(text: &str) -> SearchQuery {
        SearchQuery::new(text).unwrap()
    }

    /// Returns search, page and matches of the next answer.
    fn next(inbox: &Inbox) -> (u64, u32, Vec<String>) {
        match inbox.wait(Duration::from_secs(20)) {
            Some(Message::MatchedText {
                generation: 7,
                search,
                page,
                text,
            }) => {
                let ranges = (0..).map_while(|i| text.range(i));
                let hits = ranges.map(|r| text.text()[r].to_owned()).collect();
                (search, page, hits)
            }
            _ => panic!("expected the text of a page"),
        }
    }

    #[test]
    fn wanted_pages_arrive_with_the_matches_of_the_search() {
        let (mut reader, inbox) = reader(&["One one", "two", "someONE"]);
        reader.begin(3, query("one"));
        reader.want(&[2, 0]);
        let mut found = [next(&inbox), next(&inbox)];
        found.sort_unstable();
        let hits = |texts: &[&str]| texts.iter().map(|t| t.to_string()).collect::<Vec<_>>();
        assert_eq!(found[0], (3, 0, hits(&["One", "one"])));
        assert_eq!(found[1], (3, 2, hits(&["ONE"])));

        reader.begin(4, query("tw"));
        reader.want(&[1]);
        assert_eq!(next(&inbox), (4, 1, hits(&["tw"])));
    }

    #[test]
    fn dropping_the_reader_ends_its_threads() {
        let (mut reader, inbox) = reader(&["one"]);
        reader.want(&[0]);
        reader.begin(1, query("one"));
        reader.want(&[0]);
        next(&inbox);
        drop(reader);
        while inbox.wait(Duration::from_secs(20)).is_some() {}
        assert!(inbox.is_closed());
    }
}
