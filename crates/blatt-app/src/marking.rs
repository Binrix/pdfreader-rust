//! Finds the lines of a passage that is to be marked, away from the UI thread.
//!
//! The text of the pages in view has been read long before somebody marks it. But a passage can go
//! on for many pages, and even be the whole document.

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread;

use blatt_pdf::Quad;
use blatt_text::SelectableText;

use crate::copy::{KnownPage, read_pages};
use crate::document::{Message, Outbox};
use crate::page_map::PageMap;
use crate::selection::Span;
use crate::text::Source;

/// The lines of a passage on one page of the opened file.
pub type Lines = (u32, Arc<[Quad]>);

/// Returns the lines of `span` on a page of the window, or `None` if there are none.
pub fn lines(span: Span, page: u32, text: &SelectableText) -> Option<Arc<[Quad]>> {
    let lines = text.quads(span.on_page(page)?).into_iter();
    let lines: Vec<Quad> = lines
        .map(|corners| Quad(corners.map(|corner| [corner.x, corner.y])))
        .collect();
    (!lines.is_empty()).then(|| lines.into())
}

/// Reads one passage at a time.
#[derive(Default)]
pub struct LineReader {
    /// Number of the latest passage, 0 if none is wanted.
    latest: Arc<AtomicU64>,
    next: u64,
}

impl LineReader {
    /// Starts reading the lines of `span`, and gives up the previous passage if it is not done.
    /// `map` tells which pages of the file it goes through, and `known` are those that need not
    /// be read.
    ///
    /// Returns its number. The lines arrive as [`Message::Lines`], unless it is given up.
    pub fn read(
        &mut self,
        source: Arc<Source>,
        map: Arc<PageMap>,
        span: Span,
        known: Vec<KnownPage>,
        outbox: Outbox,
    ) -> u64 {
        self.next += 1;
        let id = self.next;
        self.latest.store(id, Ordering::Relaxed);
        let latest = Arc::clone(&self.latest);
        let answer = outbox.clone();
        let reading = thread::Builder::new().name("mark".into()).spawn(move || {
            let is_wanted = || latest.load(Ordering::Relaxed) == id;
            let lines = gather(&source, &map, span, &known, &is_wanted);
            if is_wanted() {
                answer.send(Message::Lines { passage: id, lines });
            }
        });
        if reading.is_err() {
            // The same as if there were no text, which is what the user is told then.
            let lines = Vec::new();
            outbox.send(Message::Lines { passage: id, lines });
        }
        id
    }

    /// Gives up the passage that is being read.
    pub fn cancel(&self) {
        self.latest.store(0, Ordering::Relaxed);
    }
}

fn gather(
    source: &Source,
    map: &PageMap,
    span: Span,
    known: &[KnownPage],
    is_wanted: &(dyn Fn() -> bool + Sync),
) -> Vec<Lines> {
    let found = Mutex::new(Vec::new());
    let keep = |page: u32, text: &SelectableText| {
        if let (Some(lines), Some(source)) = (lines(span, page, text), map.in_file(page)) {
            let mut found = found.lock().unwrap_or_else(PoisonError::into_inner);
            found.push((page, (source, lines)));
        }
        is_wanted()
    };
    for (page, text) in known {
        keep(*page, text);
    }
    let pages = span.start.page..=span.end.page;
    let unread = pages.filter(|page| !known.iter().any(|(known, _)| known == page));
    let unread: Vec<u32> = unread.collect();
    // Pages that cannot be read have nothing to mark.
    let _ = read_pages(source, map, &unread, is_wanted, &keep);
    let mut found = found.into_inner().unwrap_or_else(PoisonError::into_inner);
    found.sort_by_key(|(page, _)| *page);
    found.into_iter().map(|(_, lines)| lines).collect()
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::*;
    use crate::document;
    use crate::page_map::tests::{after, move_to};
    use crate::page_texts::tests::{cache, source};
    use crate::selection::Place;

    const WAIT: Duration = Duration::from_secs(20);

    fn span(start: (u32, usize), end: (u32, usize)) -> Span {
        let place = |(page, at)| Place { page, at };
        Span {
            start: place(start),
            end: place(end),
        }
    }

    #[test]
    fn lines_come_in_the_order_of_the_window_with_the_pages_of_the_file() {
        let pages = ["one\ntwo", "", "three", "four"];
        let (outbox, inbox) = document::channel(|| {});
        // The window has 2, 3, 0, 1.
        let (map, _) = after(4, vec![move_to(&[2, 3], 0)]);
        let known = vec![(1, Arc::clone(cache(&["", "four"]).get(1).unwrap()))];
        let mut reader = LineReader::default();
        let all = span((0, 2), (3, usize::MAX));
        let id = reader.read(source(&pages), Arc::new(map), all, known, outbox.clone());
        let Some(Message::Lines { passage, lines }) = inbox.wait(WAIT) else {
            panic!("no lines");
        };
        assert_eq!(passage, id);
        let found: Vec<_> = lines
            .iter()
            .map(|(page, lines)| (*page, lines.len()))
            .collect();
        assert_eq!(found, [(2, 1), (3, 1), (0, 2)]);
        // Only a part of the first word has been selected.
        let left = lines[0].1[0].bounds()[0];
        assert!(left > 22.0, "{left}");
    }

    #[test]
    fn nobody_hears_of_a_passage_that_has_been_given_up() {
        let pages = vec!["text"; 200];
        let (outbox, inbox) = document::channel(|| {});
        let map = Arc::new(crate::page_map::tests::unchanged(200));
        let source = source(&pages);
        let mut reader = LineReader::default();
        let all = span((0, 0), (199, usize::MAX));
        let mut read = || {
            let (source, map) = (Arc::clone(&source), Arc::clone(&map));
            reader.read(source, map, all, Vec::new(), outbox.clone())
        };
        read();
        let second = read();
        let Some(Message::Lines { passage, lines }) = inbox.wait(WAIT) else {
            panic!("no lines");
        };
        assert_eq!((passage, lines.len()), (second, 200));
        assert!(inbox.wait(Duration::from_millis(200)).is_none());
    }
}
