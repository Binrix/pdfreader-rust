//! What the user has changed in the open document, and the file that comes of it.
//!
//! The changes are a list since the document was opened. From it and the opened file, a thread
//! works out the bytes of the changed file after every edit. The renderer draws from these bytes,
//! and saving writes the same ones to the disk.
//!
//! Undoing goes on past a save, because what counts is the file that was opened and not the one
//! on the disk.

use std::collections::HashMap;
use std::fmt;
use std::sync::Arc;
use std::thread;

use blatt_doc::{Command, History, Moment, Pages};
use blatt_pdf::{Changes, EditError, Original, Page};
use blatt_render::{PdfFile, Renderer};
use blatt_render_hayro::HayroRenderer;
use blatt_save::Stamp;

use crate::document::{Message, Outbox};
use crate::requests::Requests;
use crate::text::Source;
use crate::versions::Version;

/// Why a document cannot be changed, worded for the user.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Refusal {
    /// The document does not allow it.
    Forbidden,
    Edit(EditError),
    /// The system could not start the thread that it takes.
    Thread(String),
}

impl fmt::Display for Refusal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Forbidden => {
                f.write_str("The author of this document does not allow changing its pages")
            }
            Self::Edit(EditError::Encrypted) => {
                f.write_str("This document is encrypted, and Blatt cannot change such files yet")
            }
            // It has opened with the password, so that is not what is wrong.
            Self::Edit(EditError::WrongKey) => f.write_str(
                "The encryption of this document is damaged, and Blatt could not protect the changes",
            ),
            Self::Edit(EditError::TooLarge) => {
                f.write_str("This document would be too large with the change")
            }
            Self::Edit(
                EditError::Unreadable | EditError::NoPageTree | EditError::WrongPageCount { .. },
            ) => f.write_str("This document is too damaged to be changed"),
            Self::Edit(e) => write!(f, "This document cannot be changed: {e}"),
            Self::Thread(reason) => write!(f, "This document cannot be changed: {reason}"),
        }
    }
}

impl std::error::Error for Refusal {}

/// The opened file, read once more to write changed versions of it.
pub struct Prepared {
    original: Arc<Original>,
    is_signed: bool,
}

/// Everything that is known about the changes to one document.
pub struct Edits {
    history: History<Pages>,
    /// `None` until the user wants to change something, since it takes a while.
    editor: Option<Editor>,
    /// Whether the original is being read.
    is_preparing: bool,
    /// Counts the edits, with each step of undoing and redoing.
    number: u64,
    /// Pages whose new look is still being worked out, and the edit that has changed them last.
    awaited: HashMap<u32, u64>,
    /// The pages as they were with the last edit that has been worked out.
    done: Pages,
    /// The file on the disk, as far as Blatt knows.
    pub stamp: Stamp,
    /// Whether the user knows what saving does to this document, see [`Caution`].
    pub is_warned: bool,
}

/// What the user has to know before a document is saved for the first time.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Caution {
    /// Its signature may not be valid any more.
    Signed,
    /// It is written anew because it is damaged.
    Damaged,
}

impl Edits {
    /// Begins with a document of `pages` pages that is on the disk as `stamp` tells.
    pub fn new(pages: u32, stamp: Stamp) -> Self {
        let pages = Pages::from_count(pages);
        Self {
            history: History::new(pages.clone()),
            editor: None,
            is_preparing: false,
            number: 0,
            awaited: HashMap::new(),
            done: pages,
            stamp,
            is_warned: false,
        }
    }

    /// Returns the pages as they are now.
    pub fn pages(&self) -> &Pages {
        self.history.state()
    }

    /// Returns whether everything is there to change the document.
    pub fn is_ready(&self) -> bool {
        self.editor.is_some()
    }

    /// Reads what it takes to change the document, which is opened as number `generation`. The
    /// answer comes as [`Message::Editable`]. Does nothing if that is under way.
    pub fn prepare(&mut self, source: Arc<Source>, generation: u64, outbox: Outbox) {
        if self.is_preparing || self.is_ready() {
            return;
        }
        self.is_preparing = true;
        let answer = {
            let outbox = outbox.clone();
            move |result| {
                outbox.send(Message::Editable { generation, result });
            }
        };
        let reading = {
            let answer = answer.clone();
            thread::Builder::new()
                .name("edit".into())
                .spawn(move || answer(read(&source)))
        };
        if let Err(e) = reading {
            answer(Err(Refusal::Thread(e.to_string())));
        }
    }

    /// Takes in the answer to [`prepare`](Self::prepare); `renderer` and `threads` are those that
    /// render the document.
    pub fn prepared(
        &mut self,
        result: Result<Prepared, Refusal>,
        generation: u64,
        renderer: HayroRenderer,
        threads: usize,
        outbox: Outbox,
    ) -> Result<(), Refusal> {
        self.is_preparing = false;
        let editor = Editor::new(result?, generation, renderer, threads, outbox)?;
        self.editor = Some(editor);
        Ok(())
    }

    /// Carries out a command. Returns `false` if it has changed nothing.
    pub fn execute(&mut self, command: Box<dyn Command<Pages>>) -> bool {
        self.is_ready() && self.history.execute(command)
    }

    pub fn undo(&mut self) -> bool {
        self.history.undo()
    }

    pub fn redo(&mut self) -> bool {
        self.history.redo()
    }

    pub fn can_undo(&self) -> bool {
        self.history.can_undo()
    }

    pub fn can_redo(&self) -> bool {
        self.history.can_redo()
    }

    /// Returns whether there is something that is not on the disk.
    pub fn is_unsaved(&self) -> bool {
        self.history.is_dirty()
    }

    /// Returns the number of the last edit.
    pub fn number(&self) -> u64 {
        self.number
    }

    /// Works out what the pages look like that the last edit has changed. The answer comes as
    /// [`Message::Revised`]; until then, [`is_awaited`](Self::is_awaited) is true for them.
    pub fn revise(&mut self, changed: impl IntoIterator<Item = u32>) {
        self.number += 1;
        for page in changed {
            self.awaited.insert(page, self.number);
        }
        if let Some(editor) = &self.editor {
            editor.want(self.number, self.pages());
        }
    }

    /// Returns whether nobody can draw a page yet as it is to be.
    pub fn is_awaited(&self, page: u32) -> bool {
        self.awaited.contains_key(&page)
    }

    /// Notes that the edit with this number has been worked out, which led to `pages`.
    pub fn revised(&mut self, number: u64, pages: Pages) {
        self.awaited.retain(|_, edit| *edit > number);
        self.done = pages;
    }

    /// Takes back all edits since the last one that has been worked out, because one of them has
    /// turned out to be impossible. Returns `false` if there are none.
    pub fn withdraw(&mut self) -> bool {
        let mut has_changed = false;
        while *self.pages() != self.done && self.history.withdraw() {
            has_changed = true;
        }
        has_changed
    }

    /// Returns what the user should be told before the document is saved for the first time.
    pub fn caution(&self) -> Option<Caution> {
        let editor = self.editor.as_ref().filter(|_| !self.is_warned)?;
        if editor.is_signed {
            return Some(Caution::Signed);
        }
        editor.original.is_damaged().then_some(Caution::Damaged)
    }

    /// Returns the document as it is now, to save or to print it. `shown` is the latest version
    /// that is being rendered, and its number.
    pub fn snapshot(&self, (number, shown): (u64, PdfFile)) -> Snapshot {
        let original = self.editor.as_ref().map(|e| Arc::clone(&e.original));
        Snapshot {
            is_latest: number == self.number,
            shown,
            original: original.map(|original| (original, changes(self.pages()))),
            moment: self.history.moment(),
        }
    }

    /// Notes that the document is on the disk as it was at `moment`, and what the file is like.
    pub fn saved(&mut self, moment: Moment, stamp: Stamp) {
        self.history.mark_saved_at(moment);
        self.stamp = stamp;
    }
}

/// The document at one moment, whatever the user does afterwards.
pub struct Snapshot {
    shown: PdfFile,
    /// Whether `shown` has all changes.
    is_latest: bool,
    /// `None` if nothing has been changed.
    original: Option<(Arc<Original>, Changes)>,
    pub moment: Moment,
}

impl Snapshot {
    /// Returns the file as the window shows it, or is about to. This can take a while.
    pub fn file(self) -> Result<PdfFile, EditError> {
        match &self.original {
            Some((original, changes)) if !self.is_latest => changed_file(original, changes),
            _ => Ok(self.shown),
        }
    }

    /// Returns the file as it is to be saved, after making sure that it can be opened again.
    /// This can take a while.
    pub fn file_to_save(self) -> Result<PdfFile, EditError> {
        let Some((original, changes)) = &self.original else {
            return Ok(self.shown);
        };
        // What has been deleted must not stay in the file.
        if original.needs_rewrite(changes) && !(self.is_latest && original.is_damaged()) {
            return Ok(original.file().with_data(original.rewrite(changes)?));
        }
        let (original, changes) = (Arc::clone(original), changes.clone());
        let file = self.file()?;
        original.check(&changes, file.data())?;
        Ok(file)
    }
}

/// Reads the opened file if it may be changed.
fn read(source: &Source) -> Result<Prepared, Refusal> {
    if !source.permissions().arrange {
        return Err(Refusal::Forbidden);
    }
    let original = Original::open(source.file()).map_err(Refusal::Edit)?;
    if original.is_damaged() {
        // Tells now whether there is enough left of it, and not only after the first edit.
        let unchanged = Changes::none(original.page_count());
        original.rewrite(&unchanged).map_err(Refusal::Edit)?;
    }
    Ok(Prepared {
        is_signed: original.is_signed(),
        original: Arc::new(original),
    })
}

/// Returns what `blatt-pdf` has to change to get these pages.
fn changes(pages: &Pages) -> Changes {
    let page = |page: &blatt_doc::PageRef| Page {
        quarter_turns: page.rotation.quarters(),
        ..Page::new(page.source as usize)
    };
    Changes {
        pages: pages.iter().map(page).collect(),
    }
}

/// Returns the changed file as fast as possible, since the user is waiting to see it. It opens with
/// the same password as the original.
fn changed_file(original: &Original, changes: &Changes) -> Result<PdfFile, EditError> {
    let data = match original.append(changes) {
        // Nothing can be appended to such a file.
        Err(EditError::Damaged) => original.rewrite(changes),
        result => result,
    };
    Ok(original.file().with_data(data?))
}

/// An edit to be worked out.
#[derive(Debug, Clone, PartialEq)]
struct Wanted {
    number: u64,
    pages: Pages,
}

/// The thread that works out what comes of the edits; dropping this ends it.
struct Editor {
    original: Arc<Original>,
    is_signed: bool,
    requests: Arc<Requests<Wanted>>,
}

impl Editor {
    fn new(
        prepared: Prepared,
        generation: u64,
        renderer: HayroRenderer,
        threads: usize,
        outbox: Outbox,
    ) -> Result<Self, Refusal> {
        let Prepared {
            original,
            is_signed,
        } = prepared;
        let requests = Arc::new(Requests::default());
        let editor = Self {
            is_signed,
            original: Arc::clone(&original),
            requests: Arc::clone(&requests),
        };
        thread::Builder::new()
            .name("edit".into())
            .spawn(move || {
                while let Some(wanted) = requests.next(None) {
                    let Wanted { number, pages } = &wanted;
                    let version = version(&original, *number, pages, renderer, threads);
                    let news = Message::Revised {
                        generation,
                        number: *number,
                        pages: pages.clone(),
                        version: version.map(Box::new),
                    };
                    requests.arrived(|request| *request == wanted);
                    if !outbox.send(news) {
                        return;
                    }
                }
            })
            .map_err(|e| Refusal::Thread(e.to_string()))?;
        Ok(editor)
    }

    /// Asks for the latest edit. Those before it that nobody has begun with are left out.
    fn want(&self, number: u64, pages: &Pages) {
        self.requests.replace(&[Wanted {
            number,
            pages: pages.clone(),
        }]);
    }
}

impl Drop for Editor {
    fn drop(&mut self) {
        self.requests.close();
    }
}

/// Writes the changed file into memory and opens it for the render threads.
fn version(
    original: &Original,
    number: u64,
    pages: &Pages,
    renderer: HayroRenderer,
    threads: usize,
) -> Result<Version, EditError> {
    let file = changed_file(original, &changes(pages))?;
    let doc = renderer.open(&file).map_err(|_| EditError::Unreadable)?;
    let (expected, found) = (pages.len(), renderer.page_count(&doc) as usize);
    if expected != found {
        return Err(EditError::WrongPageCount { expected, found });
    }
    Ok(Version::new(number, file, doc, threads))
}

#[cfg(test)]
pub mod tests {
    use std::path::Path;
    use std::time::Duration;

    use blatt_doc::{RotatePages, Rotation};
    use blatt_testkit::{locked, pdf};

    use super::*;
    use crate::document::tests::{TempFile, opened, try_open};
    use crate::document::{self, Inbox, Opened};

    const WAIT: Duration = Duration::from_secs(20);

    /// A document that is being edited.
    pub struct Desk {
        pub document: Box<Opened>,
        pub outbox: Outbox,
        inbox: Inbox,
    }

    impl Desk {
        /// Opens a file and prepares it for changes, if that is possible.
        pub fn new(file: &TempFile, password: &str) -> Result<Self, Refusal> {
            Self::try_open(&file.0, password).expect("the document should open")
        }

        /// Does the same for a file that may not open.
        pub fn try_open(file: &Path, password: &str) -> Option<Result<Self, Refusal>> {
            Some(Self::prepared(try_open(file, password)?))
        }

        fn prepared(opened: (Box<Opened>, Outbox, Inbox)) -> Result<Self, Refusal> {
            let (mut document, outbox, inbox) = opened;
            let source = Arc::clone(&document.source);
            document.edits.prepare(source, 7, outbox.clone());
            // Once more, which changes nothing.
            let source = Arc::clone(&document.source);
            document.edits.prepare(source, 7, outbox.clone());
            let mut desk = Self {
                document,
                outbox,
                inbox,
            };
            let Message::Editable { result, .. } = desk.wait(is_editable) else {
                unreachable!();
            };
            let (renderer, outbox) = (document::renderer(), desk.outbox.clone());
            let edits = &mut desk.document.edits;
            edits.prepared(result, 7, renderer, 2, outbox)?;
            Ok(desk)
        }

        /// Waits for a certain message and passes over all others.
        pub fn wait(&self, is_meant: fn(&Message) -> bool) -> Message {
            loop {
                let message = self.inbox.wait(WAIT).expect("no such message");
                if is_meant(&message) {
                    return message;
                }
            }
        }

        /// Turns a page to the right and tells the number of the edit.
        pub fn turn(&mut self, page: u32) -> u64 {
            let command = RotatePages::new([page as usize], Rotation::R90);
            assert!(self.document.edits.execute(Box::new(command)));
            self.document.edits.revise([page]);
            self.document.edits.number()
        }

        /// Waits until this edit has been worked out, and renders from it.
        pub fn settle(&mut self, edit: u64) {
            loop {
                let Message::Revised {
                    number,
                    pages,
                    version,
                    ..
                } = self.wait(is_revised)
                else {
                    unreachable!();
                };
                self.document.latest.replace(*version.unwrap());
                self.document.edits.revised(number, pages);
                if number == edit {
                    return;
                }
            }
        }

        pub fn snapshot(&self) -> Snapshot {
            let shown = self.document.latest.numbered_file();
            self.document.edits.snapshot(shown)
        }
    }

    fn is_editable(message: &Message) -> bool {
        matches!(message, Message::Editable { generation: 7, .. })
    }

    fn is_revised(message: &Message) -> bool {
        matches!(message, Message::Revised { generation: 7, .. })
    }

    /// Two pages of different size.
    fn two_pages() -> Vec<u8> {
        let pages = ["200 300", "150 220"].map(|size| (format!("/MediaBox [0 0 {size}]"), ""));
        pdf::document(pages).to_vec()
    }

    /// Makes the end of the file point nowhere, so that it has to be repaired.
    fn damaged(mut file: Vec<u8>) -> Vec<u8> {
        let end = b"startxref\n";
        let at = file.windows(end.len()).rposition(|w| w == end).unwrap();
        file.truncate(at + end.len());
        file.extend(b"999999999\n%%EOF\n");
        file
    }

    /// Returns the sizes of all pages of a file as hayro shows them.
    pub fn sizes(file: &PdfFile) -> Vec<(u32, u32)> {
        let renderer = HayroRenderer::new();
        let doc = renderer.open(file).unwrap();
        (0..renderer.page_count(&doc))
            .map(|page| renderer.page_size(&doc, page).unwrap())
            .map(|size| (size.width as u32, size.height as u32))
            .collect()
    }

    fn refusal(name: &str, file: &[u8], password: &str) -> Refusal {
        let file = TempFile::new(name, file);
        Desk::new(&file, password).err().expect("should be refused")
    }

    #[test]
    fn an_edit_reaches_the_render_threads() {
        let file = TempFile::new("edit.pdf", &two_pages());
        let mut desk = Desk::new(&file, "").unwrap();
        let edits = &desk.document.edits;
        assert!(edits.is_ready() && !edits.is_unsaved() && !edits.can_undo());
        let first = desk.turn(1);
        assert!(desk.document.edits.is_awaited(1) && !desk.document.edits.is_awaited(0));
        desk.settle(first);
        assert!(!desk.document.edits.is_awaited(1));
        let (number, doc) = desk.document.latest.take();
        assert_eq!(number, first);
        let size = document::renderer().page_size(&doc.unwrap(), 1).unwrap();
        assert_eq!((size.width, size.height), (220.0, 150.0));
        let shown = desk.document.latest.file();
        assert!(shown.data().starts_with(&two_pages()));

        // Nobody waits for what is outdated by now.
        let second = desk.turn(1);
        let third = desk.turn(0);
        desk.document
            .edits
            .revised(second, desk.document.edits.pages().clone());
        let edits = &desk.document.edits;
        assert!(edits.is_awaited(0) && !edits.is_awaited(1));
        desk.settle(third);
        assert_eq!(
            sizes(&desk.document.latest.file()),
            [(300, 200), (150, 220)]
        );
    }

    #[test]
    fn undoing_goes_on_past_a_save() {
        let file = TempFile::new("undo.pdf", &two_pages());
        let mut desk = Desk::new(&file, "").unwrap();
        let edit = desk.turn(0);
        desk.settle(edit);
        let snapshot = desk.snapshot();
        let moment = snapshot.moment.clone();
        assert_eq!(sizes(&snapshot.file_to_save().unwrap())[0], (300, 200));
        let edits = &mut desk.document.edits;
        edits.saved(moment, edits.stamp);
        assert!(!edits.is_unsaved() && edits.can_undo());
        assert!(edits.undo() && edits.is_unsaved() && edits.can_redo());
        edits.revise([0]);
        // Without waiting for the version of this edit, which is what the opened file was like.
        let saved = desk.snapshot().file_to_save().unwrap();
        assert_eq!(saved.data()[..], two_pages());
        let printed = desk.snapshot().file().unwrap();
        assert_eq!(printed.data()[..], two_pages());
        let edits = &mut desk.document.edits;
        assert!(edits.redo() && !edits.is_unsaved());
    }

    #[test]
    fn a_document_that_nobody_has_changed_is_saved_as_it_is() {
        // Also if it could not be changed.
        let bytes = pdf::protected(-4, [("/MediaBox [0 0 200 300]", "")]);
        let file = TempFile::new("copy.pdf", &bytes);
        let (document, ..) = opened(&file, "");
        let snapshot = document.edits.snapshot(document.latest.numbered_file());
        assert_eq!(snapshot.file_to_save().unwrap().data(), &bytes);
    }

    #[test]
    fn refusals_tell_why() {
        const NO_CHANGES: i64 = -4 - 8 - 1024;
        let page = [("/MediaBox [0 0 200 300]", "")];
        let forbidden = refusal("ban.pdf", &pdf::protected(NO_CHANGES, page), "");
        assert_eq!(forbidden, Refusal::Forbidden);
        // The document allows it, but there is nothing to check the key with.
        let unproven = refusal("key.pdf", &pdf::protected(-4, page), "");
        assert_eq!(unproven, Refusal::Edit(EditError::WrongKey));
        // hayro takes this cipher for none at all.
        let (_, data) = locked::FILES[2];
        let text = b"/CFM /AESV2";
        let at = data.windows(text.len()).position(|w| w == text).unwrap();
        let mut unknown = data.to_vec();
        unknown[at + 6..at + 11].copy_from_slice(b"None ");
        let unknown = refusal("unknown.pdf", &unknown, locked::USER);
        assert!(unknown.to_string().contains("cannot change such files yet"));
        // Without a tree, hayro takes the note for a page as well.
        let mut b = pdf::PdfBuilder::default();
        let tree = b.reserve();
        b.add("<< /Type /Annot /Subtype /Text /Contents (note) >>");
        let content = b.add_stream("0 0 9 9 re f");
        let page = b.add(format!("<< /Type /Page /Contents {content} 0 R >>"));
        let file = String::from_utf8(b.finish(tree, &[page], "").to_vec()).unwrap();
        let wreck = damaged(file.replace("/Kids", "/None").into_bytes());
        let wreck = refusal("wreck.pdf", &wreck, "");
        assert!(wreck.to_string().contains("too damaged"), "{wreck:?}");
    }

    #[test]
    fn a_damaged_file_is_repaired_and_the_user_is_told() {
        let file = TempFile::new("damaged.pdf", &damaged(two_pages()));
        let mut desk = Desk::new(&file, "").unwrap();
        assert_eq!(desk.document.edits.caution(), Some(Caution::Damaged));
        let edit = desk.turn(1);
        // Whether the version of the edit is there or not.
        for is_settled in [false, true] {
            if is_settled {
                desk.settle(edit);
            }
            let saved = desk.snapshot().file_to_save().unwrap();
            assert_eq!(sizes(&saved), [(200, 300), (220, 150)]);
            assert!(!Original::open(&saved).unwrap().is_damaged());
        }
        desk.document.edits.is_warned = true;
        assert_eq!(desk.document.edits.caution(), None);
    }

    #[test]
    fn a_protected_document_stays_so() {
        for (name, data) in locked::FILES {
            for password in [locked::USER, locked::OWNER] {
                let file = TempFile::new("protected.pdf", data);
                let mut desk = Desk::new(&file, password).expect(name);
                assert_eq!(desk.document.edits.caution(), None);
                let edit = desk.turn(0);
                // Before the version of the edit is there, and then that one.
                let early = desk.snapshot().file_to_save().unwrap();
                desk.settle(edit);
                let late = desk.snapshot().file_to_save().unwrap();
                assert_eq!(late.data(), desk.document.latest.file().data());
                for saved in [early, late, desk.snapshot().file().unwrap()] {
                    assert!(saved.data().starts_with(data) && saved.data().len() > data.len());
                    // Whoever opens it has to have one of the passwords again.
                    assert!(HayroRenderer::new().open(&saved.with_password("")).is_err());
                    for (password, may_print) in [(locked::USER, false), (locked::OWNER, true)] {
                        let saved = saved.with_password(password);
                        assert_eq!(sizes(&saved), [(300, 200), (200, 300)], "{name}");
                        assert_eq!(Source::new(saved).permissions().print, may_print);
                    }
                }
            }
        }
    }

    #[test]
    fn a_ban_on_changes_holds_for_all_but_the_owner() {
        for (name, data) in locked::OPEN {
            let source = |password| Source::new(PdfFile::new(data).with_password(password));
            for password in ["", "Not this one"] {
                let refused = read(&source(password)).err();
                assert_eq!(refused, Some(Refusal::Forbidden), "{name}");
            }
            let original = read(&source(locked::OWNER)).expect(name).original;
            let mut changes = Changes::none(original.page_count());
            changes.pages[0].quarter_turns = 1;
            let changed = changed_file(&original, &changes).unwrap();
            // What the owner has saved forbids the same as before.
            let may_change = |file| Source::new(file).permissions().arrange;
            assert!(!may_change(changed.with_password("")), "{name}");
            assert!(may_change(changed), "{name}");
        }
    }

    #[test]
    fn whoever_saves_a_signed_document_is_warned() {
        let mut b = pdf::PdfBuilder::default();
        let tree = b.reserve();
        let page = b.add(format!(
            "<< /Type /Page /Parent {tree} 0 R /MediaBox [0 0 200 300] >>"
        ));
        let form = "/AcroForm << /Fields [<< /FT /Sig /T (a) /V << /Type /Sig >> >>] >>";
        let file = TempFile::new("signed.pdf", &b.finish(tree, &[page], form));
        let desk = Desk::new(&file, "").unwrap();
        assert_eq!(desk.document.edits.caution(), Some(Caution::Signed));
        let file = TempFile::new("unsigned.pdf", &two_pages());
        assert_eq!(Desk::new(&file, "").unwrap().document.edits.caution(), None);
    }

    #[test]
    fn edits_that_turn_out_to_be_impossible_are_taken_back() {
        let file = TempFile::new("withdraw.pdf", &two_pages());
        let mut desk = Desk::new(&file, "").unwrap();
        let first = desk.turn(0);
        desk.settle(first);
        desk.turn(1);
        desk.turn(1);
        let edits = &mut desk.document.edits;
        assert!(edits.withdraw());
        let degrees: Vec<_> = edits.pages().iter().map(|p| p.rotation.degrees()).collect();
        assert_eq!(degrees, [90, 0]);
        assert!(edits.can_undo() && !edits.can_redo() && !edits.withdraw());
    }
}
