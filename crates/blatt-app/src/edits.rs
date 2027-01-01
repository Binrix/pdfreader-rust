//! What the user has changed in the open document, and the file that comes of it.
//!
//! The changes are a list since the document was opened. From it and the opened file, a thread
//! works out the bytes of the changed file after every edit. The renderer draws from these bytes,
//! and saving writes the same ones to the disk.
//!
//! Undoing goes on past a save, because what counts is the file that was opened and not the one
//! on the disk.

use std::collections::{BTreeSet, HashMap};
use std::fmt;
use std::sync::Arc;
use std::thread;

use blatt_doc::{Annotations, Command, History, Moment, PageRef, Pages, State};
use blatt_pdf::{
    Changes, EditError, Existing, FieldId, FieldValue, Form, Original, Page, Signature,
};
use blatt_render::{PdfFile, Renderer};
use blatt_render_hayro::HayroRenderer;
use blatt_save::Stamp;

use crate::document::{Message, Outbox};
use crate::marks::{self, Mark};
use crate::page_map::PageMap;
use crate::requests::Requests;
use crate::spot::Spot;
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
                f.write_str("The author of this document does not allow changing it")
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
    signature: Signature,
    allowed: Allowed,
    /// The annotations of each page that can be changed.
    annotations: Vec<Vec<Existing>>,
}

/// What a document allows to change, which are three permissions.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Allowed {
    /// Turning, moving and deleting pages.
    pub pages: bool,
    /// Adding, changing and deleting annotations.
    pub annotations: bool,
    /// Filling in the form.
    pub fields: bool,
}

impl Allowed {
    /// Returns whether there is any use for the tools. Filling in forms needs none.
    pub fn has_tools(self) -> bool {
        self.pages || self.annotations
    }
}

/// Everything that is known about the changes to one document.
pub struct Edits {
    history: History<State>,
    /// Where the pages of the history are in the opened file.
    map: Arc<PageMap>,
    /// How many pages that has.
    file_len: usize,
    /// `None` until the user wants to change something, since it takes a while.
    editor: Option<Editor>,
    /// Nothing until then.
    allowed: Allowed,
    /// The annotations that the opened file has, by its pages. Empty until they have been read,
    /// which does not wait for the user to change something.
    in_file: Vec<Vec<Existing>>,
    /// The form of the opened file, which is empty until then as well.
    form: Arc<Form>,
    /// Whether the original is being read.
    is_preparing: bool,
    /// Counts the edits, with each step of undoing and redoing.
    number: u64,
    /// Pages whose new look is still being worked out, and the edit that has changed them last.
    awaited: HashMap<u32, u64>,
    /// The document as it was with the last edit that has been worked out.
    done: State,
    /// The pages as they are on the disk.
    on_disk: Pages,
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
        let file_len = pages as usize;
        let state = State::new(Pages::from_count(pages));
        Self {
            map: Arc::new(PageMap::new(&state.pages, file_len)),
            file_len,
            on_disk: state.pages.clone(),
            history: History::new(state.clone()),
            editor: None,
            allowed: Allowed::default(),
            in_file: Vec::new(),
            form: Arc::default(),
            is_preparing: false,
            number: 0,
            awaited: HashMap::new(),
            done: state,
            stamp,
            is_warned: false,
        }
    }

    /// Returns the document as it is now.
    pub fn state(&self) -> &State {
        self.history.state()
    }

    /// Returns the pages as they are now.
    pub fn pages(&self) -> &Pages {
        &self.state().pages
    }

    /// Returns which annotations differ from those of the opened file.
    pub fn annotations(&self) -> &Annotations {
        &self.state().annotations
    }

    /// Notes which annotations the opened file has, by its pages, and its form. Whoever only reads
    /// wants to know that as well.
    pub fn know(&mut self, in_file: Vec<Vec<Existing>>, form: Arc<Form>) {
        if self.in_file.is_empty() {
            self.in_file = in_file;
        }
        if !self.is_ready() {
            self.form = form;
        }
    }

    /// Returns the form of the opened file. It has no fields before they are known.
    pub fn form(&self) -> &Arc<Form> {
        &self.form
    }

    /// Returns what is in a field now.
    pub fn value(&self, field: FieldId) -> Option<&FieldValue> {
        let filled_in = self.state().fields.get(field);
        filled_in.or_else(|| Some(&self.form.field(field)?.value))
    }

    /// Returns the file as it was opened, if everything is there to change it.
    pub fn original(&self) -> Option<&Arc<Original>> {
        self.editor.as_ref().map(|editor| &editor.original)
    }

    /// Returns what `blatt-pdf` has to change to get the document as it is now.
    pub fn changes(&self) -> Changes {
        changes(self.state())
    }

    /// Returns the pages in the window on which these fields are.
    pub fn pages_of(&self, fields: impl IntoIterator<Item = FieldId>) -> BTreeSet<u32> {
        let pages = fields.into_iter().flat_map(|id| self.form.pages_of(id));
        pages.filter_map(|page| self.map.shown(page)).collect()
    }

    /// Returns the annotations that a page of the opened file has there. There are none before
    /// they [are known](Self::know).
    pub fn in_file(&self, page: u32) -> &[Existing] {
        self.in_file.get(page as usize).map_or(&[], Vec::as_slice)
    }

    /// Returns the markings and notes that can be seen on a page of the opened file, in the order
    /// in which they are drawn.
    pub fn marks(&self, page: u32) -> Vec<Mark<'_>> {
        marks::on_page(page, self.in_file(page), self.annotations())
    }

    /// Returns what the document allows, which is nothing before it is ready.
    pub fn allowed(&self) -> Allowed {
        self.allowed
    }

    /// Returns which page of the opened file each of them is.
    pub fn map(&self) -> &Arc<PageMap> {
        &self.map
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
        let mut prepared = result?;
        let in_file = std::mem::take(&mut prepared.annotations);
        let allowed = prepared.allowed;
        let form = Arc::clone(prepared.original.form());
        self.editor = Some(Editor::new(
            prepared, generation, renderer, threads, outbox,
        )?);
        (self.allowed, self.in_file, self.form) = (allowed, in_file, form);
        Ok(())
    }

    /// Carries out a command. Returns `false` if it has changed nothing.
    pub fn execute(&mut self, command: Box<dyn Command<State>>) -> bool {
        self.is_ready() && self.change(|history| history.execute(command))
    }

    pub fn undo(&mut self) -> bool {
        self.change(History::undo)
    }

    pub fn redo(&mut self) -> bool {
        self.change(History::redo)
    }

    fn change(&mut self, change: impl FnOnce(&mut History<State>) -> bool) -> bool {
        let has_changed = change(&mut self.history);
        if has_changed {
            self.map = Arc::new(PageMap::new(self.pages(), self.file_len));
        }
        has_changed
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
            editor.want(self.number, self.state());
        }
    }

    /// Returns whether nobody can draw a page yet as it is to be.
    pub fn is_awaited(&self, page: u32) -> bool {
        self.awaited.contains_key(&page)
    }

    /// Notes that the edit with this number has been worked out, which led to `state`.
    pub fn revised(&mut self, number: u64, state: State) {
        self.awaited.retain(|_, edit| *edit > number);
        self.done = state;
    }

    /// Takes back the last edit for good, because the user has meant something else by it.
    pub fn take_back(&mut self) -> bool {
        self.change(History::withdraw)
    }

    /// Takes back all edits since the last one that has been worked out, because one of them has
    /// turned out to be impossible. Returns `false` if there are none.
    pub fn withdraw(&mut self) -> bool {
        let mut has_changed = false;
        while *self.state() != self.done && self.change(History::withdraw) {
            has_changed = true;
        }
        has_changed
    }

    /// Returns what the user should be told before the document is saved for the first time.
    pub fn caution(&self) -> Option<Caution> {
        let editor = self.editor.as_ref().filter(|_| !self.is_warned)?;
        match editor.signature {
            Signature::None => {}
            Signature::OpenForm if self.only_adds_values(&editor.original) => return None,
            _ => return Some(Caution::Signed),
        }
        editor.original.is_damaged().then_some(Caution::Damaged)
    }

    /// Returns whether nothing has been done but to fill in fields that were empty. Everything that
    /// somebody has signed stays as it was then.
    fn only_adds_values(&self, original: &Original) -> bool {
        let state = self.state();
        let is_untouched =
            state.annotations.is_empty() && state.pages == Pages::from_count(self.file_len as u32);
        is_untouched && !original.is_damaged() && !original.loses_values(&changes(state))
    }

    /// Returns the document as it is now, to save or to print it. `shown` is the latest version
    /// that is being rendered, and its number.
    pub fn snapshot(&self, (number, shown): (u64, PdfFile)) -> Snapshot {
        let original = self.editor.as_ref().map(|e| Arc::clone(&e.original));
        let untouched = State::new(Pages::from_count(self.file_len as u32));
        Snapshot {
            is_untouched: *self.state() == untouched,
            is_latest: number == self.number,
            shown,
            original: original.map(|original| (original, changes(self.state()))),
            time: Time {
                moment: self.history.moment(),
                pages: self.pages().clone(),
            },
        }
    }

    /// Notes that the document is on the disk as it was at that `time`, and what the file is like.
    pub fn saved(&mut self, time: Time, stamp: Stamp) {
        self.history.mark_saved_at(time.moment);
        self.on_disk = time.pages;
        self.stamp = stamp;
    }

    /// Returns the pages as they are on the disk.
    pub fn on_disk(&self) -> &Pages {
        &self.on_disk
    }

    /// Returns where a place in the window is in the file on the disk, in which reading goes on
    /// another day. A page that has been brought back or moved since the last save has another
    /// place there, or none; then it is that of the closest one before it.
    pub fn spot_on_disk(&self, spot: Spot) -> Spot {
        if self.on_disk == *self.pages() {
            return spot;
        }
        let map = PageMap::new(&self.on_disk, self.file_len);
        let place = |page: u32| map.shown(self.map.in_file(page)?);
        if let Some(there) = spot.rearranged(place) {
            // Corners of a page that is turned another way are somewhere else.
            let turn = |pages: &Pages, page: u32| pages.get(page as usize).map(|p| p.rotation);
            let is_same = |(page, corner)| turn(self.pages(), page) == turn(&self.on_disk, corner);
            let old = spot.corner.map_or(spot.page, |corner| corner.page);
            let new = there.corner.map_or(there.page, |corner| corner.page);
            let is_alike = is_same((spot.page, there.page)) && is_same((old, new));
            return Spot {
                corner: there.corner.filter(|_| is_alike),
                ..there
            };
        }
        let before = (0..spot.page).rev().find_map(place);
        let after = || (spot.page..self.map.len() as u32).find_map(place);
        Spot {
            page: before.or_else(after).unwrap_or(0),
            corner: None,
        }
    }
}

/// What the document was like when a snapshot was taken of it.
#[derive(Clone)]
pub struct Time {
    moment: Moment,
    pages: Pages,
}

/// The document at one moment, whatever the user does afterwards.
pub struct Snapshot {
    shown: PdfFile,
    /// Whether the user has changed nothing, or taken back everything.
    is_untouched: bool,
    /// Whether `shown` has all changes.
    is_latest: bool,
    /// `None` if nothing has been changed.
    original: Option<(Arc<Original>, Changes)>,
    pub time: Time,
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
        let Some((original, mut changes)) = self.original else {
            return Ok(self.shown);
        };
        if self.is_untouched {
            // Blatt can have drawn fields that have no picture, but nobody wants to save that alone.
            return Ok(original.file().clone());
        }
        let shown = changes.fields.clone();
        changes.forget_passwords(original.form());
        let is_latest = self.is_latest && changes.fields == shown;
        // What has been deleted must not stay in the file.
        if original.needs_rewrite(&changes) && !(is_latest && original.is_damaged()) {
            return Ok(original.file().with_data(original.rewrite(&changes)?));
        }
        let file = match is_latest {
            true => self.shown,
            false => changed_file(&original, &changes)?,
        };
        original.check(&changes, file.data())?;
        Ok(file)
    }
}

/// Reads the opened file if anything about it may be changed.
fn read(source: &Source) -> Result<Prepared, Refusal> {
    let permissions = source.permissions();
    let allowed = Allowed {
        pages: permissions.arrange,
        annotations: permissions.annotate,
        fields: permissions.fill,
    };
    let has_use = || {
        let document = source.document();
        let form = document.map(|document| blatt_pdf::form(document.pdf(), false));
        form.is_some_and(|form| {
            // Whatever is in a form is to be seen, even if nobody may change it.
            allowed.fields && form.is_fillable() || form.undrawn().next().is_some()
        })
    };
    if !allowed.has_tools() && !has_use() {
        return Err(Refusal::Forbidden);
    }
    let original = Original::open(source.file()).map_err(Refusal::Edit)?;
    if original.is_damaged() {
        // Tells now whether there is enough left of it, and not only after the first edit.
        let unchanged = Changes::none(original.page_count());
        original.rewrite(&unchanged).map_err(Refusal::Edit)?;
    }
    Ok(Prepared {
        signature: original.signature(),
        allowed,
        annotations: (0..original.page_count())
            .map(|page| original.annotations(page))
            .collect(),
        original: {
            // Reads its fonts now, while nobody waits for it.
            original.form();
            Arc::new(original)
        },
    })
}

/// Returns what `blatt-pdf` has to change to get this document.
fn changes(state: &State) -> Changes {
    let page = |page: &PageRef| Page {
        quarter_turns: page.rotation.quarters(),
        ..Page::new(page.source as usize)
    };
    let fields = state.fields.iter();
    let mut changes = Changes {
        pages: state.pages.iter().map(page).collect(),
        fields: fields.map(|(id, value)| (id, value.clone())).collect(),
        draws_fields: true,
        ..Changes::default()
    };
    if state.annotations.is_empty() {
        return changes;
    }
    // Annotations of pages that have been deleted wait for these to come back.
    let sources = state.pages.iter().map(|page| page.source);
    let places: HashMap<u32, usize> = sources.zip(0..).collect();
    for (_, new) in state.annotations.added() {
        if let Some(place) = places.get(&new.page) {
            let annotations = &mut changes.pages[*place].annotations;
            annotations.push(new.annotation.clone());
        }
    }
    for (page, index, revised) in state.annotations.revised() {
        if let Some(place) = places.get(&page) {
            let annotations = &mut changes.pages[*place].revised;
            annotations.insert(index as usize, revised.clone());
        }
    }
    changes
}

/// Returns the changed file as fast as possible, since the user is waiting to see it. It opens with
/// the same password as the original.
pub fn changed_file(original: &Original, changes: &Changes) -> Result<PdfFile, EditError> {
    let data = match original.append(changes) {
        // Nothing can be appended to such a file.
        Err(EditError::Damaged) => original.rewrite(changes),
        result => result,
    };
    Ok(original.file().with_data(data?))
}

/// An edit to be worked out.
#[derive(Debug, Clone)]
struct Wanted {
    number: u64,
    state: State,
}

// No two edits share a number.
impl PartialEq for Wanted {
    fn eq(&self, other: &Self) -> bool {
        self.number == other.number
    }
}

/// The thread that works out what comes of the edits; dropping this ends it.
struct Editor {
    original: Arc<Original>,
    signature: Signature,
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
            signature,
            ..
        } = prepared;
        let requests = Arc::new(Requests::default());
        let editor = Self {
            signature,
            original: Arc::clone(&original),
            requests: Arc::clone(&requests),
        };
        thread::Builder::new()
            .name("edit".into())
            .spawn(move || {
                while let Some(wanted) = requests.next(None) {
                    let Wanted { number, state } = &wanted;
                    let version = version(&original, *number, state, renderer, threads);
                    let news = Message::Revised {
                        generation,
                        number: *number,
                        state: state.clone(),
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
    fn want(&self, number: u64, state: &State) {
        self.requests.replace(&[Wanted {
            number,
            state: state.clone(),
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
    state: &State,
    renderer: HayroRenderer,
    threads: usize,
) -> Result<Version, EditError> {
    let file = changed_file(original, &changes(state))?;
    let doc = renderer.open(&file).map_err(|_| EditError::Unreadable)?;
    let (expected, found) = (state.pages.len(), renderer.page_count(&doc) as usize);
    if expected != found {
        return Err(EditError::WrongPageCount { expected, found });
    }
    Ok(Version::new(number, file, doc, threads))
}

#[cfg(test)]
pub mod tests {
    use std::path::Path;
    use std::time::Duration;

    use blatt_doc::{
        AddAnnotations, AnnotationId, DeleteAnnotations, EditAnnotations, NewAnnotation,
        RotatePages, Rotation,
    };
    use blatt_pdf::{Annotation, Edit, Markup, MarkupKind, Note, Quad};
    use blatt_testkit::{discussion, locked, pdf};

    use super::*;
    use crate::document::tests::{TempFile, opened, try_open};
    use crate::document::{self, Inbox, Opened};
    use crate::page_map::tests::{delete, move_to};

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
                    state,
                    version,
                    ..
                } = self.wait(is_revised)
                else {
                    unreachable!();
                };
                self.document.latest.replace(*version.unwrap());
                self.document.edits.revised(number, state);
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
            .revised(second, desk.document.edits.state().clone());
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
        let time = snapshot.time.clone();
        assert_eq!(sizes(&snapshot.file_to_save().unwrap())[0], (300, 200));
        let edits = &mut desk.document.edits;
        edits.saved(time, edits.stamp);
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
        const NO_CHANGES: i64 = -4 - 8 - 32 - 1024;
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
        // Some of them ban one kind of changes only.
        let notes = Allowed {
            annotations: true,
            fields: true,
            ..Allowed::default()
        };
        // Filling in forms is a permission of its own, which this one gives.
        let pages = Allowed {
            pages: true,
            fields: true,
            ..Allowed::default()
        };
        let [first, second] = locked::OPEN.map(|(name, data)| (name, data, notes));
        for (name, data, expected) in [
            first,
            second,
            ("no notes", locked::NO_NOTES, pages),
            ("no changes", locked::NO_CHANGES, Allowed::default()),
        ] {
            let source = |password| Source::new(PdfFile::new(data).with_password(password));
            for password in ["", "Not this one"] {
                let found = read(&source(password)).map(|prepared| prepared.allowed);
                let is_nothing = expected == Allowed::default();
                let expected = if is_nothing {
                    Err(Refusal::Forbidden)
                } else {
                    Ok(expected)
                };
                assert_eq!(found, expected, "{name}");
            }
            let prepared = read(&source(locked::OWNER)).expect(name);
            let all = Allowed {
                pages: true,
                annotations: true,
                fields: true,
            };
            assert_eq!(prepared.allowed, all, "{name}");
            let original = prepared.original;
            let mut changes = Changes::none(original.page_count());
            changes.pages[0].quarter_turns = 1;
            let changed = changed_file(&original, &changes).unwrap();
            // What the owner has saved forbids the same as before.
            let allowed = |file| {
                let permissions = Source::new(file).permissions();
                Allowed {
                    pages: permissions.arrange,
                    annotations: permissions.annotate,
                    fields: permissions.fill,
                }
            };
            // All of them let people fill in a form, if there were one.
            let expected = Allowed {
                fields: true,
                ..expected
            };
            assert_eq!(allowed(changed.with_password("")), expected, "{name}");
            assert_eq!(allowed(changed), all, "{name}");
        }
    }

    /// A line of text that is marked.
    fn marking(page: u32, kind: MarkupKind) -> NewAnnotation {
        let areas = [Quad::upright(20.0, 30.0, 90.0, 42.0)];
        NewAnnotation {
            page,
            annotation: Annotation::Markup(Markup::new(kind, areas, [255, 230, 51])),
        }
    }

    fn mark(pages: &[u32]) -> Box<dyn Command<State>> {
        let new = pages
            .iter()
            .map(|page| marking(*page, MarkupKind::Highlight));
        Box::new(AddAnnotations::new(new))
    }

    /// Returns how many markings each page of a file has.
    fn marked(file: &PdfFile) -> Vec<usize> {
        let original = Original::open(file).unwrap();
        let pages = 0..original.page_count();
        pages.map(|page| original.annotations(page).len()).collect()
    }

    #[test]
    fn markings_go_along_with_pages_and_come_back_after_a_save() {
        let file = TempFile::new("mark.pdf", &four_pages());
        let mut desk = Desk::new(&file, "").unwrap();
        desk.edit(mark(&[1, 2]));
        desk.edit(Box::new(RotatePages::new([1], Rotation::R90)));
        desk.edit(move_to(&[1], 4));
        let edit = desk.edit(delete(&[1]));
        desk.settle(edit);
        // The window has 0, 3, 1. Nothing is left of page 2, and nobody waits for its marking.
        assert_eq!(marked(&desk.document.latest.file()), [0, 0, 1]);
        let snapshot = desk.snapshot();
        let time = snapshot.time.clone();
        let saved = snapshot.file_to_save().unwrap();
        assert_eq!(
            (marked(&saved), heights(&saved)),
            (vec![0, 0, 1], vec![100, 130, 200])
        );
        let edits = &mut desk.document.edits;
        edits.saved(time, edits.stamp);

        // Although the page is not on the disk any more.
        assert!(edits.undo() && edits.is_unsaved());
        let edit = desk.after_edit();
        desk.settle(edit);
        let saved = desk.snapshot().file_to_save().unwrap();
        assert_eq!(marked(&saved), [0, 1, 0, 1]);
        let edits = &mut desk.document.edits;
        while edits.undo() {}
        let edit = desk.after_edit();
        desk.settle(edit);
        let saved = desk.snapshot().file_to_save().unwrap();
        assert_eq!(saved.data()[..], four_pages());
    }

    #[test]
    fn a_marking_of_the_opened_file_goes_for_good_and_comes_back() {
        for (name, data) in locked::MARKED {
            let file = TempFile::new("marked.pdf", data);
            let mut desk = Desk::new(&file, locked::USER).expect(name);
            let edits = &desk.document.edits;
            let [mark] = &edits.marks(0)[..] else {
                panic!("{name}: one marking");
            };
            assert!(mark.losses().eq(["The comment", "The answer"]));
            let id = mark.id;
            let green = [140, 235, 140];
            desk.edit(Box::new(EditAnnotations::recolor([(id, green)])));
            assert_eq!(desk.document.edits.marks(0)[0].annotation.color(), green);
            // Nothing is lost with another color, so the file is only appended to.
            let saved = desk.snapshot().file_to_save().unwrap();
            assert!(saved.data().starts_with(data));

            let edit = desk.edit(Box::new(DeleteAnnotations::new([id])));
            desk.settle(edit);
            assert!(desk.document.edits.marks(0).is_empty());
            let snapshot = desk.snapshot();
            let time = snapshot.time.clone();
            let saved = snapshot.file_to_save().unwrap();
            assert!(!saved.data().starts_with(data), "{name}");
            assert_eq!(marked(&saved), [0, 0], "{name}");
            let edits = &mut desk.document.edits;
            edits.saved(time, edits.stamp);
            assert!(edits.undo() && edits.undo());
            let edit = desk.after_edit();
            desk.settle(edit);
            let saved = desk.snapshot().file_to_save().unwrap();
            assert_eq!(saved.data()[..], *data, "{name}");
        }
    }

    #[test]
    fn notes_change_and_come_back_after_a_save() {
        let data = discussion::file("");
        let file = TempFile::new("notes.pdf", &data);
        let mut desk = Desk::new(&file, "").unwrap();
        let new = NewAnnotation {
            page: 1,
            annotation: Annotation::Note(Note::new([50.0, 60.0], [255, 230, 51], "Neu: 漢字")),
        };
        desk.edit(Box::new(AddAnnotations::new([new])));
        // Nothing is lost so far.
        let saved = desk.snapshot().file_to_save().unwrap();
        assert!(saved.data().starts_with(&data));

        let id = AnnotationId::InFile {
            page: 0,
            index: discussion::NOTE as u32,
        };
        desk.edit(Box::new(EditAnnotations::new([(
            id,
            Edit::rewritten("other"),
        )])));
        desk.edit(Box::new(EditAnnotations::new([(
            id,
            Edit::moved([9.0, 9.0]),
        )])));
        desk.edit(move_to(&[0], 2));
        let edit = desk.edit(Box::new(RotatePages::new([0, 1], Rotation::R90)));
        desk.settle(edit);
        let snapshot = desk.snapshot();
        let time = snapshot.time.clone();
        let saved = snapshot.file_to_save().unwrap();
        assert!(!contains(&saved, "note1") && !contains(&saved, "rich1"));
        let original = Original::open(&saved).unwrap();
        let texts = |page: usize| -> Vec<Arc<str>> {
            let all = original.annotations(page).into_iter();
            all.map(|existing| Arc::clone(existing.annotation.text()))
                .collect()
        };
        assert_eq!(texts(0), ["Neu: 漢字".into()]);
        assert!(texts(1).contains(&"other".into()));

        let edits = &mut desk.document.edits;
        edits.saved(time, edits.stamp);
        while edits.undo() {}
        assert!(edits.is_unsaved());
        let edit = desk.after_edit();
        desk.settle(edit);
        assert_eq!(desk.snapshot().file_to_save().unwrap().data(), &data);
    }

    #[test]
    fn whoever_only_reads_gets_to_know_the_annotations() {
        const NO_CHANGES: i64 = -4 - 8 - 32 - 1024;
        let note = "/Annots [<< /Subtype /Text /Rect [9 9 9 9] /Contents (First note1) >>]";
        let page = (format!("/MediaBox [0 0 200 300] {note}"), "");
        // Also if nobody may change them.
        for (data, count) in [
            (discussion::file(""), 7),
            (pdf::protected(NO_CHANGES, [page]), 1),
        ] {
            let file = TempFile::new("read.pdf", &data);
            let (mut document, _outbox, inbox) = opened(&file, "");
            assert!(document.edits.marks(0).is_empty());
            document.text.read_navigation();
            let navigation = loop {
                match inbox.wait(WAIT) {
                    Some(Message::Navigation { navigation, .. }) => break navigation,
                    Some(_) => {}
                    None => panic!("no navigation"),
                }
            };
            document.edits.know(navigation.annotations, navigation.form);
            let marks = document.edits.marks(0);
            assert_eq!((marks.len(), document.edits.is_ready()), (count, false));
            assert!(marks[0].text().starts_with("First note1"));
            // Nothing can be changed yet.
            let command = Box::new(DeleteAnnotations::new([marks[0].id]));
            assert!(!document.edits.execute(command));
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

    impl Desk {
        /// Carries out a command and tells the number of the edit.
        pub fn edit(&mut self, command: Box<dyn Command<State>>) -> u64 {
            assert!(self.document.edits.execute(command));
            self.after_edit()
        }

        /// Asks for the file that comes of the last edit, and tells its number.
        pub fn after_edit(&mut self) -> u64 {
            let count = self.document.edits.pages().len() as u32;
            self.document.edits.revise(0..count);
            self.document.edits.number()
        }
    }

    /// Four pages of different height, each with a word of its own.
    fn four_pages() -> Vec<u8> {
        let page = |i: usize| {
            let content = format!("BT /F 12 Tf 20 60 Td (secret{i}) Tj ET");
            (format!("/MediaBox [0 0 200 {}]", 100 + 10 * i), content)
        };
        pdf::document((0..4).map(page)).to_vec()
    }

    fn heights(file: &PdfFile) -> Vec<u32> {
        sizes(file).into_iter().map(|(_, height)| height).collect()
    }

    fn contains(file: &PdfFile, text: &str) -> bool {
        file.data()
            .windows(text.len())
            .any(|w| w == text.as_bytes())
    }

    #[test]
    fn deleted_pages_leave_the_file_and_come_back() {
        let file = TempFile::new("delete.pdf", &four_pages());
        let mut desk = Desk::new(&file, "").unwrap();
        desk.edit(move_to(&[3], 0));
        let edit = desk.edit(delete(&[1, 2]));
        desk.settle(edit);
        assert_eq!(heights(&desk.document.latest.file()), [130, 120]);
        let snapshot = desk.snapshot();
        let time = snapshot.time.clone();
        let saved = snapshot.file_to_save().unwrap();
        assert_eq!(heights(&saved), [130, 120]);
        let words = [0, 1, 2, 3].map(|i| contains(&saved, &format!("secret{i}")));
        assert_eq!(words, [false, false, true, true]);
        let edits = &mut desk.document.edits;
        edits.saved(time, edits.stamp);
        assert_eq!((edits.is_unsaved(), edits.on_disk().len()), (false, 2));

        // Although they are not on the disk any more.
        assert!(edits.undo() && edits.is_unsaved());
        let edit = desk.after_edit();
        desk.settle(edit);
        assert_eq!(heights(&desk.document.latest.file()), [130, 100, 110, 120]);
        let saved = desk.snapshot().file_to_save().unwrap();
        assert_eq!(heights(&saved), [130, 100, 110, 120]);
        assert!(contains(&saved, "secret0") && contains(&saved, "secret1"));
        assert!(desk.document.edits.undo());
        let edit = desk.after_edit();
        desk.settle(edit);
        let saved = desk.snapshot().file_to_save().unwrap();
        assert_eq!(saved.data()[..], four_pages());
    }

    #[test]
    fn nothing_is_redone_after_an_impossible_edit() {
        let file = TempFile::new("redo.pdf", &four_pages());
        let mut desk = Desk::new(&file, "").unwrap();
        desk.edit(move_to(&[0], 4));
        desk.edit(delete(&[0]));
        let edits = &mut desk.document.edits;
        assert!(edits.undo() && edits.can_redo());
        // The move has not been worked out yet, and it turns out to be impossible.
        assert!(edits.withdraw());
        assert!(!edits.can_redo() && !edits.redo());
        assert_eq!(*edits.pages(), Pages::from_count(4));
        assert_eq!(edits.map().pages_from(0), [0, 1, 2, 3]);
    }

    #[test]
    fn reading_goes_on_in_the_file_on_the_disk() {
        let page = ("/MediaBox [0 0 200 300]", "");
        let file = TempFile::new("spot.pdf", &pdf::document([page; 6]));
        let mut edits = opened(&file, "").0.edits;
        let corner = |page, above| Spot {
            page,
            corner: Some(blatt_view::PagePoint {
                page: above,
                x: 1.0,
                y: 2.0,
            }),
        };
        let start = |page| Spot { page, corner: None };
        assert_eq!(edits.spot_on_disk(corner(3, 2)), corner(3, 2));
        let mut change = |command| assert!(edits.change(|history| history.execute(command)));
        // The window has 0, 3, 4, 5, 1, of which 4 is turned.
        change(delete(&[2]));
        change(move_to(&[1], 5));
        change(Box::new(RotatePages::new([2], Rotation::R90)));
        // The disk still has all pages in their order.
        assert_eq!(edits.spot_on_disk(corner(1, 1)), corner(3, 3));
        assert_eq!(edits.spot_on_disk(corner(3, 3)), corner(5, 5));
        assert_eq!(edits.spot_on_disk(corner(3, 2)), start(5), "turned");
        assert_eq!(edits.spot_on_disk(corner(1, 0)), start(3), "not beside it");

        let time = Time {
            moment: edits.history.moment(),
            pages: edits.pages().clone(),
        };
        let stamp = edits.stamp;
        edits.saved(time, stamp);
        assert_eq!(edits.spot_on_disk(corner(3, 2)), corner(3, 2));
        while edits.undo() {}
        // Now the window has a page that the disk has not.
        assert_eq!(edits.spot_on_disk(corner(2, 2)), start(4));
        assert_eq!(edits.spot_on_disk(corner(5, 5)), corner(3, 3));
    }
}
