//! The application on the UI thread: connects window, viewer core and render threads.
//!
//! Nothing here waits. Files are read, opened and rendered by the threads in
//! [`document`](crate::document); their results arrive through an inbox.

mod arrange;
mod connect;
mod edit;
#[cfg(feature = "pixel-check")]
mod expected;
mod fill;
mod find;
#[cfg(test)]
mod headless;
mod links;
mod lists;
mod mark;
mod matches;
mod motion;
mod note;
mod pages;
mod password;
#[cfg(windows)]
mod print;
mod recent;
mod save;
mod select;
mod show;

use std::cell::RefCell;
use std::path::PathBuf;
use std::rc::Rc;
use std::time::Instant;

use blatt_render::Priority;
use blatt_view::{Config, Point, Rect};
use slint::{ComponentHandle, Timer, VecModel};

use crate::address::Opener;
use crate::backlog::{Backlog, PIXELS_PER_FRAME};
use crate::copy::Copier;
use crate::document::{self, ExpectedView, Inbox, Message, Opened, Outbox};
use crate::file_dialog::{self, FileDialog};
use crate::highlights::Highlights;
use crate::openings::Openings;
use crate::page_set::PageSet;
use crate::page_turns::PageTurns;
#[cfg(feature = "bench")]
use crate::pixels::Viewer;
use crate::scroll::Scroller;
use crate::search::{Anchor, Search};
use crate::selection::{MarkedPages, Selector};
use crate::settings::Settings;
use crate::sidebar::Sidebar;
use crate::tiles::TileList;
use crate::zoom::{View, WheelZoom, ZoomMode};
use crate::{Area, FieldSpot, MainWindow};

pub use connect::create;

/// Everything the UI thread knows.
pub struct App {
    ui: slint::Weak<MainWindow>,
    outbox: Outbox,
    inbox: Inbox,
    openings: Openings,
    document: Option<Opened>,
    /// Finished jobs of the open document.
    backlog: Backlog,
    zoom: ZoomMode,
    view: View,
    scroller: Scroller,
    wheel_zoom: WheelZoom,
    page_turns: PageTurns,
    /// Where the pages were last arranged anew, until the view moves.
    arranged: Option<arrange::Arranged>,
    tiles: TileList,
    pages: Rc<VecModel<Area>>,
    highlights: Highlights,
    search: Option<Search>,
    /// Where the next search starts, unless the user has scrolled since.
    search_from: Option<Anchor>,
    sidebar: Sidebar,
    matches_tab: matches::MatchesTab,
    selector: Selector,
    /// The highlighted areas of the selection.
    marked: MarkedPages,
    /// The mouse, while its button is held in the document.
    mouse: Option<select::Mouse>,
    /// Whether the selection may have changed since the window was last brought in line.
    selection_changed: bool,
    copier: Copier,
    copying: Option<select::Copying>,
    links: links::Links,
    editing: edit::Editing,
    marking: mark::Marking,
    filling: fill::Filling,
    /// Where the fields of the form are in view.
    field_spots: Rc<VecModel<FieldSpot>>,
    /// Around the selected markings in view.
    mark_frames: Rc<VecModel<Area>>,
    selected_pages: PageSet,
    /// The mouse, while its button is held on the thumbnails.
    drag: Option<pages::PageDrag>,
    saving: save::Saving,
    opener: Opener,
    /// Removes the notice.
    notice: Timer,
    /// Whether results have arrived that the window does not show yet.
    news: bool,
    /// Whether outline and labels of the document have been asked for.
    navigation_asked: bool,
    /// Whether the text of the pages in view is read before anybody selects it.
    reads_ahead: bool,
    /// The view when it last moved, and whether it has rested since.
    last_view: Rect,
    is_resting: bool,
    rest: Timer,
    /// Pages whose text has been asked for.
    wanted_texts: Vec<u32>,
    /// Counts the texts that have arrived.
    text_version: i32,
    /// Document position that tile and page positions in the GUI refer to.
    origin: Point,
    settings: Settings,
    animation: Timer,
    last_step: Instant,
    /// Whether the renderer announces its frames; without OpenGL it does not.
    frames_announced: bool,
    recent: recent::RecentFiles,
    /// The file that the error in the window is about.
    failed: Option<PathBuf>,
    /// The dialog that has asked for a file last.
    file_dialog: Option<FileDialog>,
    /// The document that is being printed.
    #[cfg(windows)]
    printing: Option<print::Printing>,
    #[cfg(feature = "bench")]
    pub bench: Option<crate::bench::Bench>,
    #[cfg(feature = "pixel-check")]
    pub check: Option<crate::check::PixelCheck>,
}

thread_local! {
    static APP: RefCell<Option<App>> = const { RefCell::new(None) };
}

/// Runs `f` on the application, if there is one and it is not busy.
///
/// Slint may draw, and thereby call back, from inside a call that already
/// holds the application.
pub fn with_app(f: impl FnOnce(&mut App)) {
    APP.with(|app| {
        if let Ok(mut app) = app.try_borrow_mut()
            && let Some(app) = app.as_mut()
        {
            f(app);
        }
    });
}

/// Asks the UI thread to look into its inbox; callable from any thread.
pub fn wake() {
    // Fails only when the event loop has ended, and then nobody needs the results.
    let _ = slint::invoke_from_event_loop(|| with_app(App::receive));
}

/// Frees `value` on a thread of its own, because some hundred megabytes of tiles
/// or matches take longer than a frame.
fn free<T: Send + 'static>(value: T) {
    // If there is no thread to be had, the closure and the value in it are freed right here.
    let _ = std::thread::Builder::new()
        .name("free".into())
        .spawn(move || drop(value));
}

/// Describes a document view of the given size in device pixels.
pub fn view(width: f64, height: f64, scale: f32) -> View {
    let Config {
        page_gap,
        spine_gap,
        ..
    } = Config::default();
    let pixels = |logical: f32| f64::from(logical * scale).round();
    View {
        width,
        height,
        scale,
        gap: pixels(page_gap),
        spine: pixels(spine_gap),
    }
}

impl App {
    /// Starts opening a file; the current document stays until the new one is there.
    ///
    /// If it has changes that are not saved, the user is asked first.
    pub fn open(&mut self, path: PathBuf) {
        if self.may_leave(save::Next::Open(path.clone())) {
            self.open_now(path);
        }
    }

    fn open_now(&mut self, path: PathBuf) {
        let number = self.openings.begin();
        self.close_password_dialog();
        // It may be the same file again.
        self.note_spot();
        if let Some(ui) = self.ui.upgrade() {
            ui.set_loading(document::display_name(&path).into());
        }
        self.show_error("", "");
        let spots = self.recent.history().spots();
        let outbox = self.outbox.clone();
        document::open(path, number, self.expected_view(), spots, outbox);
    }

    fn expected_view(&self) -> ExpectedView {
        ExpectedView {
            view: self.view,
            zoom: self.zoom,
            arrangement: self.settings.arrangement,
        }
    }

    fn choose_file(&mut self) {
        let Some(ui) = self.ui.upgrade() else { return };
        if self.file_dialog.as_ref().is_some_and(FileDialog::is_open) {
            return;
        }
        match file_dialog::open(ui.window()) {
            Ok(dialog) => self.file_dialog = Some(dialog),
            Err(e) => self.show_error("Cannot ask for a file", &e.to_string()),
        }
    }

    /// Opens the file that the user has chosen in the dialog.
    pub fn chosen(&mut self, path: PathBuf) {
        self.file_dialog = None;
        self.open(path);
    }

    /// Takes in what the background threads have finished.
    ///
    /// Tiles wait for the next frame if there is one to wait for.
    pub fn receive(&mut self) {
        #[cfg(feature = "bench")]
        let start = Instant::now();
        let messages = self.inbox.take();
        #[cfg(feature = "bench")]
        let count = messages.len();
        for message in messages {
            match message {
                Message::Opened(document) if self.openings.is_latest(document.generation) => {
                    if let Some(document) = self.may_show(*document) {
                        self.opened(document);
                    }
                }
                Message::Failed {
                    generation,
                    path,
                    error,
                } if self.openings.is_latest(generation) => {
                    self.close_password_dialog();
                    if let Some(ui) = self.ui.upgrade() {
                        ui.set_loading("".into());
                        ui.set_starting(false);
                    }
                    let name = document::display_name(&path);
                    self.show_error(&format!("Cannot open “{name}”"), &error.to_string());
                    self.failed = Some(path);
                    self.show_whether_removable();
                }
                Message::Locked {
                    generation,
                    locked,
                    is_wrong,
                } if self.openings.is_latest(generation) => self.ask_for_password(locked, is_wrong),
                Message::Recent(list) => self.show_recent(list),
                Message::Rendered {
                    generation,
                    job,
                    outcome,
                } => {
                    if let Some(document) = self.document_of(generation) {
                        if job.request.priority == Priority::Thumbnail {
                            document.thumbs.finish(&job, outcome);
                            document.queue.complete(&job);
                            self.news = true;
                        } else {
                            self.backlog.push(job, outcome);
                        }
                    } else if let Some(document) = self.saving.waiting(generation) {
                        // Nobody sees it yet, so there is no frame to spare.
                        document.viewer.finish(&job, outcome);
                        document.queue.complete(&job);
                    }
                }
                Message::Navigation {
                    generation,
                    navigation,
                } => {
                    if let Some(document) = self.document_of(generation) {
                        document.outline = Some(navigation.outline);
                        document.file_labels = navigation.labels;
                        document.edits.know(navigation.annotations, navigation.form);
                        document.arrange_navigation();
                        self.show_labels();
                        // What is under the mouse can have something to read.
                        self.texts_changed();
                        self.update_hover();
                        self.form_arrived();
                        self.news = true;
                    }
                }
                Message::Searched {
                    generation,
                    search: id,
                    page,
                    result,
                } => {
                    if self.document_of(generation).is_some()
                        && let Some(search) = self.search.as_mut().filter(|s| s.id == id)
                    {
                        search.add(page, result);
                        self.news = true;
                    }
                }
                Message::Unsearchable {
                    generation,
                    search: id,
                } => {
                    if self.document_of(generation).is_some()
                        && let Some(search) = self.search.as_mut().filter(|s| s.id == id)
                    {
                        search.fail();
                        self.news = true;
                    }
                }
                Message::MatchedText {
                    generation,
                    search,
                    page,
                    text,
                } => self.matched_text_arrived(generation, search, page, text),
                Message::PageText {
                    generation,
                    page,
                    text,
                    links,
                } => self.text_arrived(generation, page, text, links),
                Message::Lines { passage, lines } => self.lines_arrived(passage, lines),
                Message::Copied { copy, result } => self.copied(copy, result),
                Message::Editable { generation, result } => self.editable(generation, result),
                Message::Revised {
                    generation,
                    number,
                    state,
                    version,
                } => self.revised(generation, number, state, version),
                Message::FieldDrawn {
                    generation,
                    number,
                    picture,
                } => self.field_drawn(generation, number, picture),
                Message::Saved { generation, saved } => self.saved(generation, saved),
                #[cfg(windows)]
                Message::Printing(news) => self.printing_goes_on(news),
                Message::NotOpened { reason } => {
                    self.notify(&format!("The link could not be opened: {reason}"));
                }
                Message::Opened(_) | Message::Failed { .. } | Message::Locked { .. } => {}
            }
        }
        #[cfg(feature = "bench")]
        if let Some(bench) = &mut self.bench {
            bench.received(count, start);
        }
        if !self.frames_announced {
            // The software renderer uploads nothing.
            self.finish_jobs(u64::MAX);
            self.show_news();
            if self.selection_changed {
                self.show();
            }
        } else if self.news || self.selection_changed || !self.backlog.is_empty() {
            self.redraw();
        }
    }

    /// Returns the document if it was opened as number `generation`.
    fn document_of(&mut self, generation: u64) -> Option<&mut Opened> {
        self.document
            .as_mut()
            .filter(|document| document.generation == generation)
    }

    /// Shows new search results, thumbnails and the outline.
    fn show_news(&mut self) {
        if !std::mem::take(&mut self.news) {
            return;
        }
        if self.search.as_mut().is_some_and(Search::settle) {
            self.scroll_to_match();
        } else {
            self.show();
        }
    }

    /// Hands finished jobs to the viewer core, up to `budget` pixels of visible tiles.
    fn finish_jobs(&mut self, mut budget: u64) {
        let Some(document) = &mut self.document else {
            return;
        };
        let mut changed = false;
        while let Some((job, outcome)) = self
            .backlog
            .pop(&mut budget, |job| document.viewer.is_awaited(&job.key()))
        {
            changed |= document.viewer.finish(&job, outcome);
            document.queue.complete(&job);
        }
        if changed {
            self.show();
        }
    }

    fn opened(&mut self, document: Opened) {
        let Some(ui) = self.ui.upgrade() else { return };
        // The user can have read on while the new document was opening.
        self.note_spot();
        self.close_password_dialog();
        ui.set_document_name(document::display_name(&document.path).into());
        ui.set_has_document(true);
        ui.set_loading("".into());
        self.scroller = Scroller::default();
        self.arranged = None;
        self.tiles.clear();
        self.backlog.clear();
        self.sidebar.clear();
        self.set_search(None);
        self.search_from = None;
        self.navigation_asked = false;
        self.forget_selection();
        self.forget_links(&ui);
        self.stop_editing();
        self.forget_form();
        self.forget_saving();
        if let Some(old) = self.document.replace(document) {
            free(old);
        }
        self.show_labels();
        self.show_edits();
        // The window may have changed since the document was asked for.
        self.resume();
        self.show();
        self.note_opened();
    }

    /// Tells the window how many pages there are, and whether they have names.
    fn show_labels(&self) {
        if let (Some(ui), Some(document)) = (self.ui.upgrade(), &self.document) {
            ui.set_page_count(document.viewer.sizes().len() as i32);
            ui.set_labelled(!document.labels.is_plain());
        }
    }

    /// Reads outline and labels, and repeats the search if the search bar is still open.
    fn read_navigation(&mut self) {
        let Some(ui) = self.ui.upgrade() else { return };
        if let Some(document) = &self.document {
            document.text.read_navigation();
        }
        self.reads_ahead = true;
        self.redraw();
        if ui.get_find_open() && self.search.is_none() {
            self.find(&ui.get_find_text());
        }
    }

    fn show_error(&mut self, title: &str, text: &str) {
        self.failed = None;
        if let Some(ui) = self.ui.upgrade() {
            ui.set_error_title(title.into());
            ui.set_error_text(text.into());
            ui.set_error_removable(false);
        }
    }

    /// Prepares the next frame.
    ///
    /// This must not wait for `RenderingState::BeforeRendering`: by then Slint has
    /// created the elements of all models. Tiles and pages that come or go would
    /// follow one frame later, while everything else has already moved.
    fn before_frame(&mut self) {
        #[cfg(feature = "bench")]
        if let Some(bench) = &mut self.bench {
            bench.before_frame();
        }
        // The first frame is drawn before the window appears and before any event arrives.
        // What has been rendered while the GPU was set up belongs into it.
        self.view_changed();
        self.receive();
        // Nothing can stand in for the first page of a document, so it comes at once.
        let budget = if self.tiles.is_empty() {
            u64::MAX
        } else {
            PIXELS_PER_FRAME
        };
        self.finish_jobs(budget);
        if !self.backlog.is_empty() {
            self.redraw();
        }
        self.show_news();
        if self.is_moving() {
            self.step();
        }
        if self.selection_changed {
            self.show();
        }
    }

    fn remember_window(&mut self, ui: &MainWindow) {
        let window = ui.window();
        if window.is_minimized() {
            return;
        }
        self.settings.maximized = window.is_maximized();
        if !self.settings.maximized {
            let size = window.size().to_logical(window.scale_factor());
            self.settings.window = (size.width, size.height);
        }
    }

    /// Returns the settings to save when the program ends.
    pub fn settings(&self) -> Settings {
        self.editing.without_tools(self.settings)
    }

    /// Returns the viewer core of the open document.
    #[cfg(feature = "bench")]
    pub fn viewer(&self) -> Option<&Viewer> {
        self.document.as_ref().map(|d| &d.viewer)
    }

    /// Asks for a frame even if nothing has changed.
    pub fn redraw(&self) {
        if let Some(ui) = self.ui.upgrade() {
            ui.window().request_redraw();
        }
    }

    #[cfg(feature = "bench")]
    fn after_frame(&mut self, _api: &slint::GraphicsAPI) {
        if let Some(bench) = &mut self.bench {
            bench.after_frame();
        }
        #[cfg(feature = "pixel-check")]
        if self.check.is_some()
            && let Some(expected) = self.expected_picture()
            && let Some(check) = &mut self.check
        {
            check.frame(_api, &expected);
        }
    }
}
