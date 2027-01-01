//! Copying a passage of the document, away from the UI thread.
//!
//! The passage can be the whole document, most of which nobody has read yet.
//! Several threads read it page by page and keep nothing but the text itself.

use std::fmt;
use std::ops::ControlFlow;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, OnceLock, PoisonError};
use std::thread;

use blatt_text::{Excerpt, SelectableText};

use crate::document::{Message, Outbox};
use crate::page_map::PageMap;
use crate::selection::Span;
use crate::text::{Source, search_threads};

/// Most text to copy, in bytes. The densest document of the test corpus has
/// 13 MB on 1,298 pages; anything near this would stall the program it is pasted into.
const LIMIT: usize = 256 << 20;

/// Puts a text into the clipboard, or tells why that failed.
pub type Clipboard = Arc<Mutex<dyn FnMut(String) -> Result<(), String> + Send>>;

/// The text of a page that has been read already, and its place in the window.
pub type KnownPage = (u32, Arc<SelectableText>);

/// What has been copied.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Copied {
    /// Whether the font gives no meaning to most of the characters.
    pub is_mostly_unknown: bool,
    /// Pages that could not be read.
    pub failed: usize,
}

/// Why nothing has been copied, worded for the user.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CopyError {
    /// The document does not allow it.
    Forbidden,
    NoText,
    TooLong,
    Unreadable,
    /// In the words of the operating system.
    Clipboard(String),
}

impl fmt::Display for CopyError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Forbidden => {
                f.write_str("The author of this document does not allow copying its text")
            }
            Self::NoText => f.write_str("There is no text to copy"),
            Self::TooLong => f.write_str("This is too much text for the clipboard"),
            Self::Unreadable => f.write_str("The text of this document cannot be read"),
            Self::Clipboard(reason) => write!(f, "The text could not be copied: {reason}"),
        }
    }
}

impl std::error::Error for CopyError {}

/// Returns the clipboard of the system.
pub fn system_clipboard() -> Clipboard {
    // Kept open: on Linux the text is gone as soon as nobody holds the clipboard.
    let mut clipboard = None;
    Arc::new(Mutex::new(move |text: String| {
        let open = match &mut clipboard {
            Some(open) => open,
            slot => slot.insert(arboard::Clipboard::new().map_err(|e| e.to_string())?),
        };
        open.set_text(for_system(text)).map_err(|e| match e {
            arboard::Error::ClipboardOccupied => "another program is using the clipboard".into(),
            e => e.to_string(),
        })
    }))
}

/// Returns a clipboard that forgets everything, so that measuring does not cost the user theirs.
#[cfg(feature = "bench")]
pub fn no_clipboard() -> Clipboard {
    Arc::new(Mutex::new(|text: String| {
        std::hint::black_box(for_system(text));
        Ok(())
    }))
}

/// Ends lines the way programs on this system expect it.
fn for_system(text: String) -> String {
    if cfg!(windows) {
        text.replace('\n', "\r\n")
    } else {
        text
    }
}

/// A text for the clipboard, or `None` if nobody wants it any more.
type Gathered = Result<Option<(String, Copied)>, CopyError>;

/// Copies one passage at a time.
pub struct Copier {
    clipboard: Clipboard,
    /// Number of the latest copy, 0 if none is wanted.
    latest: Arc<AtomicU64>,
    next: u64,
}

impl Copier {
    /// Creates a copier that writes to `clipboard`.
    pub fn new(clipboard: Clipboard) -> Self {
        Self {
            clipboard,
            latest: Arc::default(),
            next: 0,
        }
    }

    /// Starts copying `span` and gives up the previous copy if it is not done. `map` tells which
    /// pages of the file it goes through.
    ///
    /// `known` are pages of it that need not be read. Returns the number of the
    /// copy; its end is reported as [`Message::Copied`], unless it is given up.
    pub fn copy(
        &mut self,
        source: Arc<Source>,
        map: Arc<PageMap>,
        span: Span,
        known: Vec<KnownPage>,
        outbox: Outbox,
    ) -> u64 {
        self.start(outbox, move |is_wanted| {
            gather(&source, &map, span, &known, LIMIT, is_wanted)
        })
    }

    /// Copies a text that is at hand; otherwise the same as [`copy`](Self::copy).
    ///
    /// Not for text of the pages, because nobody asks whether the document allows it.
    pub fn copy_text(&mut self, text: String, outbox: Outbox) -> u64 {
        let done = Copied {
            is_mostly_unknown: false,
            failed: 0,
        };
        self.start(outbox, move |_| Ok(Some((text, done))))
    }

    /// Runs `gather` and puts its text into the clipboard, both on a thread of their own.
    ///
    /// `gather` gets a function that tells whether anybody still wants the text.
    fn start(
        &mut self,
        outbox: Outbox,
        gather: impl FnOnce(&(dyn Fn() -> bool + Sync)) -> Gathered + Send + 'static,
    ) -> u64 {
        self.next += 1;
        let id = self.next;
        self.latest.store(id, Ordering::Relaxed);
        let latest = Arc::clone(&self.latest);
        let clipboard = Arc::clone(&self.clipboard);
        let answer = outbox.clone();
        let copying = thread::Builder::new().name("copy".into()).spawn(move || {
            let is_wanted = || latest.load(Ordering::Relaxed) == id;
            let result = match gather(&is_wanted) {
                Ok(Some((text, copied))) => {
                    let mut write = clipboard.lock().unwrap_or_else(PoisonError::into_inner);
                    // Checked under the lock, so that an older copy never replaces a newer one.
                    if !is_wanted() {
                        return;
                    }
                    write(text).map(|()| copied).map_err(CopyError::Clipboard)
                }
                Ok(None) => return,
                Err(e) => Err(e),
            };
            answer.send(Message::Copied { copy: id, result });
        });
        if let Err(e) = copying {
            let result = Err(CopyError::Clipboard(e.to_string()));
            outbox.send(Message::Copied { copy: id, result });
        }
        id
    }

    /// Gives up the current copy; the clipboard keeps what it has.
    pub fn cancel(&self) {
        self.latest.store(0, Ordering::Relaxed);
    }
}

/// Puts the text of `span` together, page by page on lines of their own.
///
/// Returns `None` if `is_wanted` says no before it is done. All text of the pages that gets into
/// the clipboard comes through here, so this is where a document can forbid it.
fn gather(
    source: &Source,
    map: &PageMap,
    span: Span,
    known: &[KnownPage],
    limit: usize,
    is_wanted: &(dyn Fn() -> bool + Sync),
) -> Gathered {
    if !source.permissions().copy {
        return Err(CopyError::Forbidden);
    }
    let first = span.start.page;
    let count = (span.end.page - first) as usize + 1;
    let excerpts: Vec<OnceLock<Excerpt>> = vec![OnceLock::new(); count];
    let size = AtomicUsize::new(0);
    // Returns whether to go on.
    let keep = |page: u32, text: &SelectableText| {
        let excerpt = span.on_page(page).map(|chars| text.excerpt(chars));
        let mut excerpt = excerpt.unwrap_or_default();
        excerpt.text.shrink_to_fit();
        let before = size.fetch_add(excerpt.text.len(), Ordering::Relaxed);
        let fits = before + excerpt.text.len() <= limit;
        if let Some(slot) = excerpts.get((page - first) as usize).filter(|_| fits) {
            let _ = slot.set(excerpt);
        }
        fits && is_wanted()
    };
    for (page, text) in known {
        keep(*page, text);
    }
    let unread: Vec<u32> = (0..count)
        .filter(|&i| excerpts[i].get().is_none())
        .map(|i| first + i as u32)
        .collect();
    let failed = read_pages(source, map, &unread, is_wanted, &keep);
    let failed = failed.ok_or(CopyError::Unreadable)?;
    if !is_wanted() {
        return Ok(None);
    }
    if size.into_inner() > limit {
        return Err(CopyError::TooLong);
    }
    let (text, unknown) = join(excerpts.into_iter().filter_map(OnceLock::into_inner));
    if text.is_empty() {
        return Err(if failed > 0 {
            CopyError::Unreadable
        } else {
            CopyError::NoText
        });
    }
    let copied = Copied {
        is_mostly_unknown: unknown,
        failed,
    };
    Ok(Some((text, copied)))
}

/// Reads the text of these `pages` of the window on several threads and hands each to `keep`, which
/// returns whether to go on. So does `is_wanted`.
///
/// Returns how many could not be read and came without text, or `None` if that goes for the whole
/// document.
pub fn read_pages(
    source: &Source,
    map: &PageMap,
    pages: &[u32],
    is_wanted: &(dyn Fn() -> bool + Sync),
    keep: &(dyn Fn(u32, &SelectableText) -> bool + Sync),
) -> Option<usize> {
    if pages.is_empty() {
        return Some(0);
    }
    let doc = source.document()?;
    let (taken, failed) = (AtomicUsize::new(0), AtomicUsize::new(0));
    let work = || {
        let wanted = std::iter::from_fn(|| {
            let nth = taken.fetch_add(1, Ordering::Relaxed);
            let page = pages.get(nth).filter(|_| is_wanted())?;
            Some(map.in_file(*page)? as usize)
        });
        doc.for_each_page_text(wanted, |page, text| {
            if text.is_err() {
                failed.fetch_add(1, Ordering::Relaxed);
            }
            let text = SelectableText::new(text.unwrap_or_default());
            let page = map.shown(page as u32);
            if page.is_some_and(|page| keep(page, &text)) {
                ControlFlow::Continue(())
            } else {
                // The other threads need not go on either.
                taken.fetch_max(pages.len(), Ordering::Relaxed);
                ControlFlow::Break(())
            }
        });
    };
    thread::scope(|scope| {
        for _ in 1..search_threads().min(pages.len()) {
            let _ = thread::Builder::new()
                .name("read".into())
                .spawn_scoped(scope, work);
        }
        work();
    });
    Some(failed.into_inner())
}

/// Joins pages with line breaks and returns whether most of the characters are unknown.
///
/// Pages without text leave no empty lines.
fn join(pages: impl Iterator<Item = Excerpt>) -> (String, bool) {
    let mut all = Excerpt::default();
    for page in pages.filter(|page| !page.text.is_empty()) {
        if !all.text.is_empty() {
            all.text.push('\n');
        }
        all.text.push_str(&page.text);
        all.chars += page.chars;
        all.unknown += page.unknown;
    }
    let unknown = all.is_mostly_unknown();
    (all.text, unknown)
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use blatt_text::PdfFile;

    use super::*;
    use crate::document::{self, Inbox};
    use crate::page_map::tests::{after, delete, move_to, unchanged};
    use crate::page_texts::tests::{cache, locked_sources, protected_source, source};
    use crate::selection::Place;

    fn span(start: (u32, usize), end: (u32, usize)) -> Span {
        let place = |(page, at)| Place { page, at };
        Span {
            start: place(start),
            end: place(end),
        }
    }

    fn all(pages: u32) -> Span {
        span((0, 0), (pages - 1, usize::MAX))
    }

    /// A map for more pages than any of these documents has.
    fn map() -> Arc<PageMap> {
        Arc::new(unchanged(300))
    }

    fn text(source: &Source, span: Span, known: &[KnownPage]) -> Result<String, CopyError> {
        let result = gather(source, &map(), span, known, LIMIT, &|| true);
        result.map(|text| text.expect("nobody gave it up").0)
    }

    /// A clipboard that only remembers.
    fn clipboard() -> (Clipboard, Arc<Mutex<Vec<String>>>) {
        let written = Arc::new(Mutex::new(Vec::new()));
        let log = Arc::clone(&written);
        let clipboard = Arc::new(Mutex::new(move |text: String| {
            log.lock().unwrap().push(text);
            Ok(())
        }));
        (clipboard, written)
    }

    fn answer(inbox: &Inbox) -> Option<(u64, Result<Copied, CopyError>)> {
        match inbox.wait(Duration::from_secs(20)) {
            Some(Message::Copied { copy, result }) => Some((copy, result)),
            _ => None,
        }
    }

    #[test]
    fn pages_come_in_order_and_empty_ones_leave_no_trace() {
        let pages: Vec<String> = (0..200).map(|i| format!("page {i}\nend {i}")).collect();
        let copied = text(&source(&pages), all(200), &[]).unwrap();
        assert_eq!(copied, pages.join("\n"));
        let source = source(&["", "one", "", "", "two", ""]);
        assert_eq!(text(&source, all(6), &[]).unwrap(), "one\ntwo");
        let empty = text(&source, span((2, 0), (3, usize::MAX)), &[]);
        assert_eq!(empty, Err(CopyError::NoText));
    }

    #[test]
    fn a_passage_starts_and_ends_within_pages() {
        let source = source(&["one two", "three", "four five"]);
        assert_eq!(
            text(&source, span((0, 4), (2, 4)), &[]).unwrap(),
            "two\nthree\nfour"
        );
        assert_eq!(text(&source, span((1, 1), (1, 3)), &[]).unwrap(), "hr");
    }

    #[test]
    fn text_comes_in_the_order_of_the_window() {
        let source = source(&["one", "two", "three", "four"]);
        // The window has three, one, four.
        let (map, _) = after(4, vec![delete(&[1]), move_to(&[1], 0)]);
        let copy = |span, known: &[KnownPage]| {
            let result = gather(&source, &map, span, known, LIMIT, &|| true);
            result.unwrap().unwrap().0
        };
        assert_eq!(copy(all(3), &[]), "three\none\nfour");
        assert_eq!(copy(span((0, 2), (1, 2)), &[]), "ree\non");
        let known: Vec<KnownPage> = cache(&["", "planted"]).in_range(1..=1).collect();
        assert_eq!(copy(all(3), &known), "three\nplanted\nfour");
    }

    #[test]
    fn known_pages_are_not_read_again() {
        let known: Vec<KnownPage> = cache(&["planted"]).in_range(0..=0).collect();
        let source = source(&["one", "two"]);
        assert_eq!(text(&source, all(2), &known).unwrap(), "planted\ntwo");
        let broken = Source::new(PdfFile::new(*b"not a PDF"));
        assert_eq!(text(&broken, all(1), &known).unwrap(), "planted");
        assert_eq!(text(&broken, all(2), &known), Err(CopyError::Unreadable));
    }

    #[test]
    fn a_ban_on_copying_leaves_the_clipboard_alone() {
        let known: Vec<KnownPage> = cache(&["one", "two"]).in_range(0..=1).collect();
        // Without the bit for copying, with and without the one for printing.
        for permissions in [-4 - 16, -4 - 16 - 4] {
            let source = protected_source(permissions, &["one", "two"]);
            // Nothing helps: neither a part of a page nor pages that have been read already.
            for (span, known) in [
                (all(2), Vec::new()),
                (all(2), known.clone()),
                (span((0, 1), (0, 2)), known.clone()),
            ] {
                let (clipboard, written) = clipboard();
                let (outbox, inbox) = document::channel(|| {});
                let mut copier = Copier::new(clipboard);
                let id = copier.copy(Arc::clone(&source), map(), span, known, outbox);
                assert_eq!(answer(&inbox), Some((id, Err(CopyError::Forbidden))));
                assert!(written.lock().unwrap().is_empty());
            }
        }
        // A ban on printing is none on copying.
        let source = protected_source(-4 - 4, &["one", "two"]);
        assert_eq!(text(&source, all(2), &[]).unwrap(), "one\ntwo");
    }

    #[test]
    fn a_password_opens_what_is_to_be_copied() {
        use blatt_testkit::locked;

        for source in locked_sources(locked::USER) {
            assert_eq!(text(&source, all(2), &[]), Err(CopyError::Forbidden));
        }
        for source in locked_sources(locked::OWNER) {
            let copied = text(&source, all(2), &[]).unwrap();
            assert_eq!(copied, format!("{}\nSeite 2", locked::TEXT));
        }
        for source in locked_sources("wrong") {
            assert_eq!(text(&source, all(2), &[]), Err(CopyError::Unreadable));
        }
    }

    #[test]
    fn umlauts_survive() {
        let source = source(&["Gr\\374\\337e aus K\\366ln"]);
        assert_eq!(text(&source, all(1), &[]).unwrap(), "Grüße aus Köln");
    }

    #[test]
    fn too_much_text_is_refused() {
        let source = source(&["word"; 50]);
        let result = gather(&source, &map(), all(50), &[], 100, &|| true);
        assert_eq!(result, Err(CopyError::TooLong));
    }

    #[test]
    fn unreadable_text_is_reported() {
        let excerpt = |text: &str, unknown| Excerpt {
            text: text.into(),
            chars: 4,
            unknown,
        };
        assert!(join([excerpt("a", 3), excerpt("b", 2)].into_iter()).1);
        assert!(!join([excerpt("a", 4), excerpt("b", 0)].into_iter()).1);
    }

    #[test]
    fn copying_can_be_given_up_halfway() {
        let source = source(&["word"; 300]);
        let read = AtomicUsize::new(0);
        let is_wanted = || read.fetch_add(1, Ordering::Relaxed) < 40;
        assert_eq!(
            gather(&source, &map(), all(300), &[], LIMIT, &is_wanted),
            Ok(None)
        );
        let checks = read.into_inner();
        assert!(checks < 100, "went on for {checks} checks");
    }

    #[test]
    fn a_new_copy_replaces_the_old_one() {
        let (clipboard, written) = clipboard();
        let (outbox, inbox) = document::channel(|| {});
        let mut copier = Copier::new(Arc::clone(&clipboard));
        let source = source(&["word"; 300]);
        // Holds back the first copy even if it is done before the second one begins.
        let held = clipboard.lock().unwrap();
        let old = copier.copy(
            Arc::clone(&source),
            map(),
            all(300),
            Vec::new(),
            outbox.clone(),
        );
        let new = copier.copy(source, map(), span((0, 0), (0, 2)), Vec::new(), outbox);
        drop(held);
        assert_ne!(old, new);
        let (id, result) = answer(&inbox).unwrap();
        assert!(id == new && result.is_ok());
        while answer(&inbox).is_some() {}
        assert_eq!(*written.lock().unwrap(), ["wo"]);
    }

    #[test]
    fn a_cancelled_copy_leaves_the_clipboard_alone() {
        let (clipboard, written) = clipboard();
        let (outbox, inbox) = document::channel(|| {});
        let mut copier = Copier::new(Arc::clone(&clipboard));
        let held = clipboard.lock().unwrap();
        copier.copy(source(&["word"; 100]), map(), all(100), Vec::new(), outbox);
        copier.cancel();
        drop(held);
        assert_eq!(answer(&inbox), None);
        assert!(written.lock().unwrap().is_empty());
    }

    #[test]
    fn a_text_at_hand_is_copied_as_it_is() {
        let (clipboard, written) = clipboard();
        let (outbox, inbox) = document::channel(|| {});
        let mut copier = Copier::new(clipboard);
        let id = copier.copy_text("https://example.org/".into(), outbox);
        let (copied, result) = answer(&inbox).unwrap();
        assert!(copied == id && result.is_ok());
        assert_eq!(*written.lock().unwrap(), ["https://example.org/"]);
    }

    #[test]
    fn a_failing_clipboard_is_reported() {
        let clipboard = Arc::new(Mutex::new(|_| Err("it is in use".to_owned())));
        let (outbox, inbox) = document::channel(|| {});
        let mut copier = Copier::new(clipboard);
        copier.copy(source(&["word"]), map(), all(1), Vec::new(), outbox);
        let (_, result) = answer(&inbox).unwrap();
        assert_eq!(
            result.unwrap_err().to_string(),
            "The text could not be copied: it is in use"
        );
    }

    #[test]
    fn lines_end_as_the_system_expects() {
        let expected = if cfg!(windows) { "a\r\nb" } else { "a\nb" };
        assert_eq!(for_system("a\nb".into()), expected);
    }
}
