//! Opening documents and rendering their pages, away from the UI thread.

use std::ffi::OsStr;
use std::fmt;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::thread;

use blatt_doc::State;
use blatt_pdf::EditError;
use blatt_render::{PdfFile, Renderer, Size};
use blatt_render_hayro::{Error, HayroDoc, HayroRenderer};
use blatt_save::Stamp;
use blatt_text::{MatchedText, SelectableText};
use blatt_view::{Arrangement, Config, Job, JobQueue, Layout, PageSlot, Plan, Rect};

use crate::copy::{Copied, CopyError};
use crate::edits::{Edits, Prepared, Refusal};
use crate::field_pictures::Picture;
use crate::history::Spots;
use crate::labels::Labels;
use crate::links::PageLinks;
use crate::marking::Lines;
use crate::match_texts::MatchReader;
use crate::outline::Outline;
use crate::page_texts::{self, PageCache, PageReader};
use crate::pixels::{Outcome, Viewer};
#[cfg(windows)]
use crate::printing::News;
use crate::recent::{self, Entry};
use crate::saving::Saved;
use crate::search::PageResult;
use crate::spot::Spot;
use crate::text::{Navigation, Source, TextReader};
use crate::thumbs::Thumbs;
use crate::turns::Turn;
use crate::versions::{Latest, Version};
use crate::zoom::{RowSize, View, ZoomMode};

/// Size used for pages whose own size cannot be read: A4.
pub const FALLBACK_PAGE: Size = Size {
    width: 595.0,
    height: 842.0,
};

/// Raster threads for visible and for other tiles, the best split in the GUI spike.
const RASTER_THREADS: (u16, u16) = (4, 2);

/// Why a document could not be opened, worded for the user.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum OpenError {
    NotFound,
    Folder,
    AccessDenied,
    /// Any other error, in the words of the operating system.
    Unreadable(String),
    NotAPdf,
    Damaged,
    UnsupportedEncryption,
    NoPages,
}

impl fmt::Display for OpenError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NotFound => f.write_str("The file does not exist."),
            Self::Folder => f.write_str("This is a folder, not a PDF file."),
            Self::AccessDenied => f.write_str("You have no permission to read the file."),
            Self::Unreadable(reason) => write!(f, "The file cannot be read: {reason}"),
            Self::NotAPdf => f.write_str("This is not a PDF file."),
            Self::Damaged => f.write_str("The file is damaged and cannot be displayed."),
            Self::UnsupportedEncryption => {
                f.write_str("The document uses a kind of encryption that Blatt does not support.")
            }
            Self::NoPages => f.write_str("The document has no pages."),
        }
    }
}

impl std::error::Error for OpenError {}

impl From<io::Error> for OpenError {
    fn from(e: io::Error) -> Self {
        match e.kind() {
            io::ErrorKind::NotFound => Self::NotFound,
            io::ErrorKind::IsADirectory => Self::Folder,
            io::ErrorKind::PermissionDenied => Self::AccessDenied,
            _ => Self::Unreadable(e.to_string()),
        }
    }
}

/// News from the background threads for the UI thread.
///
/// `generation` tells which opening it belongs to; everything from an older
/// one is outdated.
pub enum Message {
    Opened(Box<Opened>),
    Failed {
        generation: u64,
        path: PathBuf,
        error: OpenError,
    },
    /// The file waits for its password, see [`unlock`].
    Locked {
        generation: u64,
        locked: Locked,
        /// Whether one has been tried, which was wrong.
        is_wrong: bool,
    },
    /// The files opened lately, the last one first.
    Recent(Vec<Entry>),
    Rendered {
        generation: u64,
        job: Job,
        outcome: Outcome,
    },
    Navigation {
        generation: u64,
        navigation: Box<Navigation>,
    },
    /// This page of the opened file has been searched by the search of this number.
    Searched {
        generation: u64,
        search: u64,
        page: u32,
        result: PageResult,
    },
    /// The document's text cannot be read at all.
    Unsearchable {
        generation: u64,
        search: u64,
    },
    /// The text of a page of the opened file for the list of matches; empty if it cannot be read.
    MatchedText {
        generation: u64,
        search: u64,
        page: u32,
        text: MatchedText,
    },
    /// The text of a page of the opened file for selecting and its links; empty if they cannot be
    /// read.
    PageText {
        generation: u64,
        page: u32,
        text: Arc<SelectableText>,
        links: PageLinks,
    },
    /// The lines of a passage that is to be marked, by the pages of the opened file. Pages without
    /// text are missing.
    Lines {
        /// The number of the passage.
        passage: u64,
        lines: Vec<Lines>,
    },
    /// The copy of this number is done.
    Copied {
        copy: u64,
        result: Result<Copied, CopyError>,
    },
    /// The document can be changed, or not.
    Editable {
        generation: u64,
        result: Result<Prepared, Refusal>,
    },
    /// An edit has been worked out.
    Revised {
        generation: u64,
        /// The number of the edit.
        number: u64,
        /// What it has led to.
        state: State,
        version: Result<Box<Version>, EditError>,
    },
    /// The field that the user is filling in has been drawn.
    FieldDrawn {
        generation: u64,
        /// The number of the request.
        number: u64,
        /// `None` if that does not work.
        picture: Option<Picture>,
    },
    /// Saving has ended, one way or the other.
    Saved {
        generation: u64,
        saved: Saved,
    },
    /// The job at the printer goes on or has ended.
    #[cfg(windows)]
    Printing(News),
    /// The system could not open the address of a link.
    NotOpened {
        /// In the words of the system.
        reason: String,
    },
}

/// A file that has been read, but does not open without a password.
pub struct Locked {
    /// Absolute.
    pub path: PathBuf,
    file: PdfFile,
    stamp: Stamp,
}

/// A document that is open and already rendering its first page.
pub struct Opened {
    /// Number of the opening, as in [`Message`].
    pub generation: u64,
    /// Absolute.
    pub path: PathBuf,
    /// Where reading stopped the last time; the viewer is already there.
    pub spot: Option<Spot>,
    pub viewer: Viewer,
    pub queue: RenderQueue,
    /// What the render threads draw from.
    pub latest: Arc<Latest>,
    pub edits: Edits,
    pub thumbs: Thumbs,
    pub text: TextReader,
    pub match_reader: MatchReader,
    /// Where the text comes from when the user copies some of it.
    pub source: Arc<Source>,
    pub page_reader: PageReader,
    /// What the page reader has read so far, for selecting and for following links.
    pub page_texts: PageCache,
    /// The sizes of the pages as the opened file has them.
    pub file_sizes: Vec<Size>,
    /// `None` until it has been read.
    pub outline: Option<Outline>,
    /// Those of the pages in the window, and those that the opened file has.
    pub labels: Labels,
    pub file_labels: Labels,
}

impl Opened {
    /// Returns where the pages are and which part of them is in view.
    pub fn layout_and_viewport(&self) -> (&Layout, Rect) {
        (self.viewer.layout(), self.viewer.viewport())
    }

    /// Hands the jobs of a plan to the render threads.
    ///
    /// Those for pages whose changes are still being worked out have to wait. Once they can be
    /// drawn, [`Viewer::plan`](blatt_view::Viewer::plan) names them again.
    pub fn render(&self, plan: Plan) {
        self.queue.replace(self.drawable(plan.jobs));
    }

    /// Does the same for the thumbnails, which are rendered while there is nothing else to do.
    pub fn render_thumbs(&self, jobs: Vec<Job>) {
        self.queue.replace_spare(self.drawable(jobs));
    }

    fn drawable(&self, mut jobs: Vec<Job>) -> Vec<Job> {
        jobs.retain(|job| !self.edits.is_awaited(job.request.page));
        jobs
    }

    /// Brings outline and labels in line with the pages in the window.
    pub fn arrange_navigation(&mut self) {
        self.labels = self.file_labels.arranged(self.edits.map());
        let Some(mut outline) = self.outline.take() else {
            return;
        };
        outline.arrange(|place| {
            let page = self.edits.map().shown(place.page)?;
            // Without a point, the top of the page is meant, whichever side of it that is.
            let y = place.at.map_or(0.0, |(x, y)| {
                let turn = self.turn(page);
                turn.shown(blatt_text::Point { x, y }).y
            });
            Some((page, y))
        });
        self.outline = Some(outline);
    }

    /// Returns how far a page has been turned since the document was opened.
    pub fn turn(&self, page: u32) -> Turn {
        let slot = self.viewer.layout().page(page);
        slot.map_or(Turn::default(), |slot| self.turn_of(slot))
    }

    fn turn_of(&self, slot: &PageSlot) -> Turn {
        Turn::of(self.edits.pages(), slot)
    }
}

/// The job queue of one document; dropping it ends the document's render threads.
pub struct RenderQueue(Arc<JobQueue>);

impl std::ops::Deref for RenderQueue {
    type Target = JobQueue;

    fn deref(&self) -> &JobQueue {
        &self.0
    }
}

impl Drop for RenderQueue {
    fn drop(&mut self) {
        self.0.close();
    }
}

/// Sends messages to the UI thread and wakes it up.
#[derive(Clone)]
pub struct Outbox {
    messages: Sender<Message>,
    /// Set while a wake-up is on its way, so a burst of tiles causes only one.
    waking: Arc<AtomicBool>,
    /// Set once there is an event loop that can be woken.
    running: Arc<AtomicBool>,
    wake: fn(),
}

/// The UI thread's end of an [`Outbox`].
pub struct Inbox {
    messages: Receiver<Message>,
    waking: Arc<AtomicBool>,
    running: Arc<AtomicBool>,
}

/// Creates a channel to the UI thread; `wake` asks it to look into its [`Inbox`].
pub fn channel(wake: fn()) -> (Outbox, Inbox) {
    let (tx, rx) = mpsc::channel();
    let waking = Arc::new(AtomicBool::new(false));
    let running = Arc::new(AtomicBool::new(false));
    let outbox = Outbox {
        messages: tx,
        waking: Arc::clone(&waking),
        running: Arc::clone(&running),
        wake,
    };
    let inbox = Inbox {
        messages: rx,
        waking,
        running,
    };
    (outbox, inbox)
}

impl Outbox {
    /// Returns `false` once the UI is gone.
    pub fn send(&self, message: Message) -> bool {
        if self.messages.send(message).is_err() {
            return false;
        }
        if self.running.load(Ordering::Acquire) && !self.waking.swap(true, Ordering::AcqRel) {
            (self.wake)();
        }
        true
    }
}

impl Inbox {
    /// Lets senders wake the UI thread from now on.
    ///
    /// Look into the inbox afterwards: what arrived before did not wake anyone.
    pub fn start(&self) {
        self.running.store(true, Ordering::Release);
    }

    /// Takes everything that has arrived.
    pub fn take(&self) -> Vec<Message> {
        // Cleared first, so a message arriving meanwhile wakes the UI again.
        self.waking.store(false, Ordering::Release);
        self.messages.try_iter().collect()
    }

    /// Waits for the next message.
    #[cfg(test)]
    pub fn wait(&self, timeout: std::time::Duration) -> Option<Message> {
        self.messages.recv_timeout(timeout).ok()
    }

    /// Returns whether nobody is left who could send anything.
    #[cfg(test)]
    pub fn is_closed(&self) -> bool {
        self.messages.try_recv().err() == Some(mpsc::TryRecvError::Disconnected)
    }
}

/// The view a document is going to have, as far as known when opening it.
#[derive(Debug, Clone, Copy)]
pub struct ExpectedView {
    pub view: View,
    pub zoom: ZoomMode,
    pub arrangement: Arrangement,
}

/// Opens a document on a background thread and starts rendering where reading stopped.
///
/// That page renders for the expected view, before the UI has even heard of the document; at
/// start this happens while the window is created.
///
/// A file that needs a password comes back as [`Message::Locked`].
pub fn open(path: PathBuf, generation: u64, expected: ExpectedView, spots: Spots, outbox: Outbox) {
    let path = recent::absolute(&path);
    let file = {
        let path = path.clone();
        move || read(&path)
    };
    open_file(path, file, generation, expected, spots, outbox);
}

/// Does the same as [`open`] for a file that needs a password.
///
/// If `password` is wrong, the file comes back once more.
pub fn unlock(
    locked: Locked,
    password: &str,
    generation: u64,
    expected: ExpectedView,
    spots: Spots,
    outbox: Outbox,
) {
    let file = locked.file.with_password(password);
    let stamp = locked.stamp;
    open_file(
        locked.path,
        move || Ok((file, stamp)),
        generation,
        expected,
        spots,
        outbox,
    );
}

/// Opens what `file` returns, which may take its time.
fn open_file(
    path: PathBuf,
    file: impl FnOnce() -> Result<(PdfFile, Stamp), OpenError> + Send + 'static,
    generation: u64,
    expected: ExpectedView,
    spots: Spots,
    outbox: Outbox,
) {
    let opening = {
        let outbox = outbox.clone();
        let path = path.clone();
        thread::Builder::new().name("open".into()).spawn(move || {
            let loading = file().and_then(|(file, stamp)| Ok((load(file)?, stamp)));
            let answer = match loading {
                Ok((Loading::Done(loaded), stamp)) => {
                    let spot = spots.find(&path);
                    return start(loaded, path, stamp, spot, generation, expected, outbox);
                }
                Ok((Loading::Locked(file), stamp)) => Message::Locked {
                    generation,
                    is_wrong: !file.password().is_empty(),
                    // There is no use for a wrong password any more.
                    locked: Locked {
                        path,
                        file: file.with_password(""),
                        stamp,
                    },
                },
                Err(error) => Message::Failed {
                    generation,
                    path,
                    error,
                },
            };
            outbox.send(answer);
        })
    };
    if let Err(e) = opening {
        outbox.send(Message::Failed {
            generation,
            path,
            error: e.into(),
        });
    }
}

/// Returns the name of a file as shown to the user.
pub fn display_name(path: &Path) -> String {
    path.file_name()
        .unwrap_or(OsStr::new("Untitled"))
        .to_string_lossy()
        .into_owned()
}

struct Loaded {
    renderer: HayroRenderer,
    doc: HayroDoc,
    file: PdfFile,
    sizes: Vec<Size>,
}

/// What has become of a file that is no broken one.
enum Loading {
    Done(Loaded),
    /// Its password is missing or wrong.
    Locked(PdfFile),
}

fn read(path: &Path) -> Result<(PdfFile, Stamp), OpenError> {
    match blatt_save::read(path) {
        Ok((data, stamp)) => Ok((PdfFile::new(data), stamp)),
        // Windows calls this a missing permission.
        Err(_) if path.is_dir() => Err(OpenError::Folder),
        Err(e) => Err(e.into()),
    }
}

/// Returns the renderer for the pages in the window.
pub fn renderer() -> HayroRenderer {
    HayroRenderer::with_raster_threads_by_priority(RASTER_THREADS.0, RASTER_THREADS.1)
}

fn load(file: PdfFile) -> Result<Loading, OpenError> {
    let renderer = renderer();
    let doc = match renderer.open(&file) {
        Ok(doc) => doc,
        Err(Error::PasswordRequired) => return Ok(Loading::Locked(file)),
        Err(Error::UnsupportedEncryption) => return Err(OpenError::UnsupportedEncryption),
        Err(Error::Thread(reason)) => return Err(OpenError::Unreadable(reason)),
        Err(_) if has_pdf_header(file.data()) => return Err(OpenError::Damaged),
        Err(_) => return Err(OpenError::NotAPdf),
    };
    let sizes: Vec<Size> = (0..renderer.page_count(&doc))
        .map(|page| {
            renderer
                .page_size(&doc, page)
                .ok()
                .filter(is_usable)
                .unwrap_or(FALLBACK_PAGE)
        })
        .collect();
    if sizes.is_empty() {
        return Err(OpenError::NoPages);
    }
    Ok(Loading::Done(Loaded {
        renderer,
        doc,
        file,
        sizes,
    }))
}

/// Looks for the header, which need not be at the very start, in the first 1024 bytes.
fn has_pdf_header(data: &[u8]) -> bool {
    data[..data.len().min(1024)]
        .windows(5)
        .any(|w| w == b"%PDF-")
}

fn is_usable(size: &Size) -> bool {
    let ok = |v: f32| v.is_finite() && v > 0.0;
    ok(size.width) && ok(size.height)
}

/// Hands the document to the UI and turns the calling thread into its first render thread.
fn start(
    loaded: Loaded,
    path: PathBuf,
    stamp: Stamp,
    spot: Option<Spot>,
    generation: u64,
    expected: ExpectedView,
    outbox: Outbox,
) {
    let Loaded {
        renderer,
        doc,
        file,
        sizes,
    } = loaded;
    let ExpectedView {
        view,
        zoom,
        arrangement,
    } = expected;
    let spot = spot.map(|spot| spot.within(sizes.len()));
    let row = RowSize::of(arrangement, &sizes, spot.map_or(0, |spot| spot.page));
    let thumbs = Thumbs::new(sizes.clone());
    let edits = Edits::new(sizes.len() as u32, stamp);
    let file_sizes = sizes.clone();
    let mut viewer = Viewer::new(sizes, Config::default());
    let zoom = row.map_or(viewer.zoom(), |row| zoom.zoom(row, view));
    let size = (view.width, view.height);
    let plan = viewer.arrange(arrangement, zoom, view.scale, size, |layout, start| {
        // A page can be narrower than the document, so its beginning is not that of the document.
        let begin = Spot {
            page: 0,
            corner: None,
        };
        spot.unwrap_or(begin)
            .viewport(layout, start)
            .unwrap_or(start)
    });

    let queue = Arc::new(JobQueue::new());
    queue.replace(plan.jobs);
    let latest = Arc::new(Latest::new(Version::new(0, file.clone(), doc, 1)));
    let source = Arc::new(Source::new(file));
    let opened = Message::Opened(Box::new(Opened {
        generation,
        path,
        spot,
        viewer,
        queue: RenderQueue(Arc::clone(&queue)),
        latest: Arc::clone(&latest),
        edits,
        thumbs,
        text: TextReader::new(Arc::clone(&source), generation, outbox.clone()),
        match_reader: MatchReader::new(Arc::clone(&source), generation, outbox.clone()),
        page_reader: PageReader::new(Arc::clone(&source), generation, outbox.clone()),
        page_texts: PageCache::new(page_texts::LIMIT),
        source,
        file_sizes,
        outline: None,
        labels: Labels::default(),
        file_labels: Labels::default(),
    }));
    // Sent before any tile, so the UI knows the document when the first one arrives.
    if !outbox.send(opened) {
        return;
    }
    for _ in 1..render_threads() {
        // Fewer render threads are slower but still work.
        if !latest.add() {
            break;
        }
        let (latest, queue, outbox) = (Arc::clone(&latest), Arc::clone(&queue), outbox.clone());
        let _ = thread::Builder::new().name("render".into()).spawn(move || {
            render(renderer, &latest, &queue, generation, &outbox);
        });
    }
    render(renderer, &latest, &queue, generation, &outbox);
}

/// About half the cores, so that raster threads and the UI find room next to them.
pub fn render_threads() -> usize {
    // Counts hardware threads, of which common processors have two per core.
    let threads = thread::available_parallelism().map_or(4, usize::from);
    threads.div_ceil(4).clamp(2, 4)
}

fn render(
    renderer: HayroRenderer,
    latest: &Latest,
    queue: &JobQueue,
    generation: u64,
    outbox: &Outbox,
) {
    while let Some(job) = queue.pop() {
        let (version, doc) = latest.take();
        let open = || renderer.open(&latest.file());
        let outcome = match doc.map_or_else(open, Ok) {
            Err(e) => Outcome::Failed(e.to_string()),
            Ok(mut doc) => {
                let outcome = match renderer.render_tile(&doc, &job.request, &job.cancel) {
                    Ok(Some(tile)) => job.cut(&tile),
                    Ok(None) => Outcome::Cancelled,
                    Err(e) => {
                        // A page that makes hayro panic takes its document down; the other
                        // pages still render in a new one.
                        if e == Error::WorkerGone
                            && let Ok(fresh) = open()
                        {
                            doc = fresh;
                        }
                        Outcome::Failed(e.to_string())
                    }
                };
                latest.give_back(version, doc);
                outcome
            }
        };
        if !outbox.send(Message::Rendered {
            generation,
            job,
            outcome,
        }) {
            break;
        }
    }
}

#[cfg(test)]
pub mod tests {
    use std::time::Duration;

    use blatt_testkit::locked as testkit;

    use super::*;
    use crate::history::History;

    pub const VIEW: ExpectedView = ExpectedView {
        view: View {
            width: 400.0,
            height: 300.0,
            scale: 1.0,
            gap: 16.0,
            spine: 4.0,
        },
        zoom: ZoomMode::Percent(100),
        arrangement: Arrangement {
            pairs: false,
            cover: false,
            paged: false,
        },
    };

    /// A file that is removed again.
    pub struct TempFile(pub PathBuf);

    impl TempFile {
        pub fn new(name: &str, bytes: &[u8]) -> Self {
            let path = std::env::temp_dir().join(format!("blatt-{}-{name}", std::process::id()));
            std::fs::write(&path, bytes).unwrap();
            Self(path)
        }
    }

    impl Drop for TempFile {
        fn drop(&mut self) {
            let _ = std::fs::remove_file(&self.0);
        }
    }

    /// A file that waits for its password.
    pub fn locked(name: &str) -> Locked {
        let (_, stamp) = blatt_save::read(&std::env::current_exe().unwrap()).unwrap();
        Locked {
            path: name.into(),
            file: PdfFile::new(testkit::FILES[0].1),
            stamp,
        }
    }

    /// Opens a file as number 7 and returns the document, with the channel for what follows.
    pub fn opened(file: &TempFile, password: &str) -> (Box<Opened>, Outbox, Inbox) {
        try_open(&file.0, password).expect("the document should open")
    }

    /// Does the same as [`opened`] for a file that may not open.
    pub fn try_open(file: &Path, password: &str) -> Option<(Box<Opened>, Outbox, Inbox)> {
        let (outbox, inbox) = channel(|| {});
        open(file.into(), 7, VIEW, Spots::none(), outbox.clone());
        let mut news = inbox.wait(Duration::from_secs(20));
        if let Some(Message::Locked { locked, .. }) = news {
            unlock(locked, password, 7, VIEW, Spots::none(), outbox.clone());
            news = inbox.wait(Duration::from_secs(20));
        }
        match news {
            Some(Message::Opened(document)) => Some((document, outbox, inbox)),
            _ => None,
        }
    }

    fn empty_pages(count: usize) -> Arc<[u8]> {
        blatt_testkit::pdf::document(vec![("/MediaBox [0 0 200 300]", ""); count])
    }

    fn load_error(path: &Path) -> OpenError {
        let loading = read(path).and_then(|(file, _)| load(file));
        loading.err().expect("loading should fail")
    }

    #[test]
    fn broken_files_are_told_apart() {
        let missing = std::env::temp_dir().join("blatt-no-such-file.pdf");
        assert_eq!(load_error(&missing), OpenError::NotFound);

        for (name, bytes) in [("empty.pdf", &b""[..]), ("text.pdf", b"just some text")] {
            let file = TempFile::new(name, bytes);
            assert_eq!(load_error(&file.0), OpenError::NotAPdf, "{name}");
        }
        let file = TempFile::new("cut.pdf", b"%PDF-1.7\n1 0 obj\n<< /Type");
        assert_eq!(load_error(&file.0), OpenError::Damaged);
    }

    #[test]
    fn a_folder_is_not_a_document() {
        assert_eq!(load_error(&std::env::temp_dir()), OpenError::Folder);
    }

    #[test]
    fn opening_delivers_the_document_and_then_its_first_page() {
        let file = TempFile::new("two.pdf", &empty_pages(2));
        let (outbox, inbox) = channel(|| {});
        open(file.0.clone(), 7, VIEW, Spots::none(), outbox);

        let wait = || {
            inbox
                .messages
                .recv_timeout(Duration::from_secs(20))
                .expect("no message")
        };
        let Message::Opened(document) = wait() else {
            panic!("the document comes first");
        };
        assert_eq!(document.generation, 7);
        let Opened {
            mut viewer, queue, ..
        } = *document;
        assert_eq!(viewer.layout().pages().len(), 2);
        while !viewer.frame().complete {
            let Message::Rendered {
                generation: 7,
                job,
                outcome,
            } = wait()
            else {
                panic!("only tiles follow");
            };
            viewer.finish(&job, outcome);
            queue.complete(&job);
        }
    }

    #[test]
    fn reading_goes_on_in_the_very_first_job() {
        use crate::recent::Change;

        // Pages of three sizes, so that the zoom depends on the page.
        let sizes = ["200 300", "300 200", "150 210"];
        let file = TempFile::new(
            "long.pdf",
            &blatt_testkit::pdf::document(
                (0..900).map(|page| (format!("/MediaBox [0 0 {}]", sizes[page % 3]), "")),
            ),
        );
        let spot = Spot {
            page: 700,
            corner: None,
        };
        let history = History::new(Some(std::env::temp_dir().join("blatt-no-such-list.txt")));
        history.note(Change::Opened {
            path: file.0.clone(),
            spot,
            pages: 900,
        });
        let fitted = ExpectedView {
            zoom: ZoomMode::FitWidth,
            ..VIEW
        };
        for arrangement in [(false, false), (true, false), (true, true)] {
            let (pairs, paged) = arrangement;
            let arrangement = Arrangement {
                pairs,
                paged,
                cover: false,
            };
            goes_on_at(
                700,
                &file,
                &history,
                ExpectedView {
                    arrangement,
                    ..fitted
                },
            );
        }
    }

    /// Checks that a file opens on a page noted before, and that its row is what is rendered.
    fn goes_on_at(page: u32, file: &TempFile, history: &History, fitted: ExpectedView) {
        let (outbox, inbox) = channel(|| {});
        open(file.0.clone(), 1, fitted, history.spots(), outbox);

        let Some(Message::Opened(document)) = inbox.wait(Duration::from_secs(20)) else {
            panic!("the document comes first");
        };
        assert_eq!(document.spot.unwrap().page, page);
        let viewer = &document.viewer;
        let row = RowSize::of(fitted.arrangement, viewer.sizes(), page).unwrap();
        assert_eq!(viewer.zoom(), fitted.zoom.zoom(row, VIEW.view));
        let mut in_view = viewer.layout().pages_in(viewer.viewport());
        assert_eq!(in_view.next().unwrap().index, page);
        let first = inbox.wait(Duration::from_secs(20));
        let Some(Message::Rendered { job, .. }) = first else {
            panic!("a tile follows");
        };
        let near = page - 1..=page + 3;
        assert!(near.contains(&job.request.page), "{:?}", job.request);
    }

    #[test]
    fn the_first_row_is_in_view_as_a_whole_if_others_are_wider() {
        let sizes = ["200 300", "200 300", "900 300", "900 300"];
        let pages = sizes.map(|size| (format!("/MediaBox [0 0 {size}]"), ""));
        let file = TempFile::new("wide.pdf", &blatt_testkit::pdf::document(pages));
        for pairs in [false, true] {
            let whole = ExpectedView {
                zoom: ZoomMode::FitPage,
                arrangement: Arrangement {
                    pairs,
                    ..Arrangement::default()
                },
                ..VIEW
            };
            let (outbox, inbox) = channel(|| {});
            open(file.0.clone(), 1, whole, Spots::none(), outbox);
            let Some(Message::Opened(document)) = inbox.wait(Duration::from_secs(20)) else {
                panic!("the document comes first");
            };
            let (layout, view) = document.layout_and_viewport();
            let row = layout.row_of(0).unwrap().rect;
            assert!(view.x <= row.x && view.right() >= row.right(), "{view:?}");
        }
    }

    #[test]
    fn a_locked_file_opens_once_the_password_is_right() {
        for (name, data) in testkit::FILES {
            let file = TempFile::new("locked.pdf", data);
            let (outbox, inbox) = channel(|| {});
            open(file.0.clone(), 3, VIEW, Spots::none(), outbox.clone());
            let ask = |was_wrong: bool| match inbox.wait(Duration::from_secs(20)) {
                Some(Message::Locked {
                    generation: 3,
                    locked,
                    is_wrong,
                }) if is_wrong == was_wrong => {
                    assert_eq!(locked.path, file.0);
                    // Whatever has been tried is gone.
                    assert_eq!(locked.file.password(), "");
                    locked
                }
                _ => panic!("{name}: the password should be asked for"),
            };
            let try_with = |locked, password| {
                unlock(locked, password, 3, VIEW, Spots::none(), outbox.clone());
            };
            try_with(ask(false), "Schluessel");
            try_with(ask(true), "");
            // The empty password is the same as none.
            try_with(ask(false), testkit::USER);
            let Some(Message::Opened(mut document)) = inbox.wait(Duration::from_secs(20)) else {
                panic!("{name}: the document should open");
            };
            assert_eq!((document.generation, &document.path), (3, &file.0));
            assert_eq!(document.viewer.layout().pages().len(), 2);
            // What reads the text has got the password as well.
            assert_eq!(document.source.document().unwrap().page_count(), 2);
            while !document.viewer.frame().complete {
                let Some(Message::Rendered { job, outcome, .. }) =
                    inbox.wait(Duration::from_secs(20))
                else {
                    panic!("{name}: only tiles follow");
                };
                assert!(!matches!(outcome, Outcome::Failed(_)), "{name}");
                document.viewer.finish(&job, outcome);
                document.queue.complete(&job);
            }
        }
    }

    #[test]
    fn a_locked_file_that_is_broken_is_not_asked_for_twice() {
        // The password is right, but there are no pages.
        let (_, data) = testkit::FILES[1];
        let text = String::from_utf8_lossy(data);
        let kids = text.find("/Kids").unwrap();
        let mut data = data.to_vec();
        data[kids..kids + 5].copy_from_slice(b"/None");
        let file = PdfFile::new(data);
        let is_locked = |loading| matches!(loading, Ok(Loading::Locked(_)));
        assert!(is_locked(load(file.clone())));
        assert!(is_locked(load(file.with_password("wrong"))));
        let opened = load(file.with_password(testkit::USER));
        assert!(!is_locked(opened));
    }

    #[test]
    fn closing_a_document_ends_its_threads() {
        let file = TempFile::new("close.pdf", &empty_pages(1));
        let (outbox, inbox) = channel(|| {});
        open(file.0.clone(), 1, VIEW, Spots::none(), outbox);
        // Dropping the messages drops the document; the channel then loses its last sender.
        while inbox
            .messages
            .recv_timeout(Duration::from_secs(20))
            .map(drop)
            != Err(mpsc::RecvTimeoutError::Disconnected)
        {}
    }

    #[test]
    fn failures_name_the_file() {
        let (outbox, inbox) = channel(|| {});
        let path = PathBuf::from("no/such/report.pdf");
        open(path.clone(), 3, VIEW, Spots::none(), outbox);
        let message = inbox.messages.recv_timeout(Duration::from_secs(20));
        let Ok(Message::Failed {
            generation: 3,
            path: failed,
            error,
        }) = message
        else {
            panic!("expected a failure");
        };
        assert_eq!(failed, std::env::current_dir().unwrap().join(path));
        assert_eq!(error, OpenError::NotFound);
    }

    #[test]
    fn a_burst_wakes_the_ui_once() {
        static WAKES: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
        let (outbox, inbox) = channel(|| {
            WAKES.fetch_add(1, Ordering::Relaxed);
        });
        let send = || {
            outbox.send(Message::Failed {
                generation: 0,
                path: PathBuf::new(),
                error: OpenError::NoPages,
            })
        };
        send();
        assert_eq!(WAKES.load(Ordering::Relaxed), 0, "no event loop yet");
        inbox.start();
        send();
        send();
        assert_eq!(WAKES.load(Ordering::Relaxed), 1);
        assert_eq!(inbox.take().len(), 3);
        send();
        assert_eq!(WAKES.load(Ordering::Relaxed), 2);
    }
}
