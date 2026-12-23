//! The application on the UI thread: connects window, viewer core and render threads.
//!
//! Nothing here waits. Files are read, opened and rendered by the threads in
//! [`document`](crate::document); their results arrive through an inbox.

use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::{Duration, Instant};

use blatt_render::Priority;
use blatt_text::SearchQuery;
use blatt_view::{Config, Point, Rect};
use slint::winit_030::{EventResult, WinitWindowAccessor, winit::event::WindowEvent};
use slint::{ComponentHandle, Model, ModelRc, RenderingState, Timer, TimerMode, VecModel};

use crate::backlog::{Backlog, PIXELS_PER_FRAME};
use crate::document::{self, ExpectedView, Inbox, Message, Opened, Outbox};
use crate::highlights::Highlights;
use crate::keys::{Command, ListKey};
use crate::pixels::Viewer;
use crate::scroll::{self, Bar, Scroller};
use crate::search::{Anchor, Search};
use crate::settings::{Settings, Tab};
use crate::sidebar::{self, Goal, Sidebar};
use crate::strips::Scene;
use crate::tiles::TileList;
use crate::zoom::{self, View, WheelZoom, ZoomMode};
use crate::{Area, MainWindow, SidebarTab};

/// Slint reports 60 pixels per wheel notch; browsers scroll by about 100.
const WHEEL_FACTOR: f32 = 100.0 / 60.0;
/// Wheel movements from this size on are notches and get eased. Smaller ones
/// come from touchpads, which move smoothly by themselves.
const NOTCH: f32 = 30.0;
/// Distance per arrow key in logical pixels.
const LINE: f64 = 60.0;
/// Share of the view that a page key moves by; the rest helps to find the line again.
const SCREEN: f64 = 0.9;
/// Farthest the view may move from the origin of the tile positions, in
/// pixels, so that positions stay exact in the 32-bit floats of the GUI.
const MAX_DISTANCE: f64 = 100_000.0;
/// Interval of the animation timer, twice per frame at 120 Hz.
const TICK: Duration = Duration::from_millis(4);
/// Pause between the first complete page and reading outline and labels, in
/// which the window appears.
const NAVIGATION_DELAY: Duration = Duration::from_millis(50);

/// Everything the UI thread knows.
pub struct App {
    ui: slint::Weak<MainWindow>,
    outbox: Outbox,
    inbox: Inbox,
    /// Number of the latest opening; results of earlier ones are outdated.
    latest: u64,
    /// The open document and the number of its opening.
    document: Option<(u64, Opened)>,
    /// Finished jobs of the open document.
    backlog: Backlog,
    zoom: ZoomMode,
    view: View,
    scroller: Scroller,
    wheel_zoom: WheelZoom,
    tiles: TileList,
    pages: Rc<VecModel<Area>>,
    highlights: Highlights,
    search: Option<Search>,
    /// Where the next search starts, unless the user has scrolled since.
    search_from: Option<Anchor>,
    sidebar: Sidebar,
    /// Whether results have arrived that the window does not show yet.
    news: bool,
    /// Whether outline and labels of the document have been asked for.
    navigation_asked: bool,
    /// Document position that tile and page positions in the GUI refer to.
    origin: Point,
    settings: Settings,
    animation: Timer,
    last_step: Instant,
    /// Whether the renderer announces its frames; without OpenGL it does not.
    frames_announced: bool,
    choosing_file: bool,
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
    let gap = f64::from(Config::default().page_gap * scale).round();
    View {
        width,
        height,
        scale,
        gap,
    }
}

/// Creates the window, connects it and stores the application for [`with_app`].
///
/// `loading` names a document that is already being opened, with number 0.
///
/// # Errors
///
/// Returns an error if there is no way to show a window.
pub fn create(
    settings: Settings,
    outbox: Outbox,
    inbox: Inbox,
    loading: Option<&Path>,
) -> Result<MainWindow, slint::PlatformError> {
    let ui = MainWindow::new()?;
    let window = ui.window();
    let (width, height) = settings.window;
    window.set_size(slint::LogicalSize::new(width, height));
    window.set_maximized(settings.maximized);

    let tiles = TileList::new();
    let pages = Rc::new(VecModel::default());
    ui.set_tiles(tiles.images());
    ui.set_tile_areas(tiles.areas());
    ui.set_pages(ModelRc::from(pages.clone()));
    ui.set_version(env!("CARGO_PKG_VERSION").into());
    ui.set_sidebar_open(settings.sidebar_open);
    ui.set_sidebar_tab(match settings.sidebar_tab {
        Tab::Outline => SidebarTab::Outline,
        Tab::Thumbnails => SidebarTab::Thumbnails,
    });
    ui.set_sidebar_width(settings.sidebar_width);
    if let Some(path) = loading {
        ui.set_loading(document::display_name(path).into());
    }

    connect(&ui);
    let frames_announced = window
        .set_rendering_notifier(|state, _api| match state {
            // The very first frame is drawn into the hidden window, without a redraw event.
            RenderingState::RenderingSetup => with_app(App::before_frame),
            #[cfg(feature = "bench")]
            RenderingState::AfterRendering => with_app(|app| app.after_frame(_api)),
            _ => {}
        })
        .is_ok();

    let app = App {
        ui: ui.as_weak(),
        outbox,
        inbox,
        latest: 0,
        document: None,
        backlog: Backlog::default(),
        zoom: settings.zoom,
        view: view(settings.view.0, settings.view.1, settings.device_scale),
        scroller: Scroller::default(),
        wheel_zoom: WheelZoom::default(),
        tiles,
        pages,
        highlights: Highlights::new(&ui),
        search: None,
        search_from: None,
        sidebar: Sidebar::new(&ui),
        news: false,
        navigation_asked: false,
        origin: Point::default(),
        settings,
        animation: Timer::default(),
        last_step: Instant::now(),
        frames_announced,
        choosing_file: false,
        #[cfg(feature = "bench")]
        bench: None,
        #[cfg(feature = "pixel-check")]
        check: None,
    };
    app.inbox.start();
    APP.with(|slot| *slot.borrow_mut() = Some(app));
    Ok(ui)
}

fn connect(ui: &MainWindow) {
    ui.on_open(|| with_app(App::choose_file));
    ui.on_quit(|| {
        let _ = slint::quit_event_loop();
    });
    ui.on_dismiss_error(|| with_app(|app| app.show_error("", "")));
    ui.on_go_to(|text| with_app(|app| app.go_to(&text)));
    ui.on_zoom_in(|| with_app(|app| app.run(Command::ZoomIn)));
    ui.on_zoom_out(|| with_app(|app| app.run(Command::ZoomOut)));
    ui.on_actual_size(|| with_app(|app| app.run(Command::ActualSize)));
    ui.on_fit_width(|| with_app(|app| app.run(Command::FitWidth)));
    ui.on_fit_page(|| with_app(|app| app.run(Command::FitPage)));
    ui.on_view_changed(|| with_app(App::view_changed));
    ui.on_wheel(|dx, dy, x, y, ctrl, shift| {
        with_app(|app| app.wheel((dx, dy), (x, y), ctrl, shift));
    });
    ui.on_scroll_to_x(|position| with_app(|app| app.scroll_bar(Some(position), None)));
    ui.on_scroll_to_y(|position| with_app(|app| app.scroll_bar(None, Some(position))));
    ui.on_find_edited(|text| with_app(|app| app.find(&text)));
    ui.on_find_step(|by| with_app(|app| app.find_step(by)));
    ui.on_find_closed(|| with_app(App::end_search));
    ui.on_sidebar_changed(|| with_app(App::view_changed));
    ui.on_list_wheel(|dy| with_app(|app| app.list_wheel(dy)));
    ui.on_list_scroll_to(|position| with_app(|app| app.list_scroll_bar(position)));
    ui.on_open_entry(|entry| with_app(|app| app.go_to_entry(entry as u32)));
    ui.on_toggle_entry(|entry| with_app(|app| app.toggle_entry(entry as u32)));
    ui.on_open_page(|page| with_app(|app| app.go_to_page(page as u32)));
    ui.on_list_key(|text| {
        let key = ListKey::from_key(&text);
        if let Some(key) = key {
            with_app(|app| app.list_key(key));
        }
        key.is_some()
    });
    let weak = ui.as_weak();
    ui.on_key(move |text, ctrl, shift, alt| {
        let Some(command) = Command::from_key(&text, ctrl, shift, alt) else {
            return false;
        };
        // The first four move the focus or call back, which the busy application would miss.
        match (command, weak.upgrade()) {
            (Command::EnterPage, Some(ui)) => ui.invoke_edit_page(),
            (Command::Find, Some(ui)) if ui.get_has_document() => ui.invoke_open_find(),
            (Command::Leave, Some(ui)) => ui.invoke_close_find(),
            (Command::ToggleSidebar, Some(ui)) => ui.invoke_toggle_sidebar(),
            (Command::FindNext | Command::FindPrevious, Some(ui))
                if ui.get_has_document() && !ui.get_find_open() =>
            {
                ui.invoke_open_find();
            }
            _ => with_app(|app| app.run(command)),
        }
        true
    });

    // Slint 1.19 offers no file drop on Windows, but the window library below it does.
    let weak = ui.as_weak();
    ui.window().on_winit_window_event(move |_, event| {
        let hovering = match event {
            WindowEvent::RedrawRequested => {
                with_app(App::before_frame);
                return EventResult::Propagate;
            }
            WindowEvent::HoveredFile(_) => true,
            WindowEvent::HoveredFileCancelled => false,
            WindowEvent::DroppedFile(path) => {
                with_app(|app| app.open(path.clone()));
                false
            }
            _ => return EventResult::Propagate,
        };
        if let Some(ui) = weak.upgrade() {
            ui.set_dragging_file(hovering);
        }
        EventResult::Propagate
    });
}

impl App {
    /// Starts opening a file; the current document stays until the new one is there.
    pub fn open(&mut self, path: PathBuf) {
        self.latest += 1;
        if let Some(ui) = self.ui.upgrade() {
            ui.set_loading(document::display_name(&path).into());
        }
        self.show_error("", "");
        let expected = ExpectedView {
            view: self.view,
            zoom: self.zoom,
        };
        document::open(path, self.latest, expected, self.outbox.clone());
    }

    fn choose_file(&mut self) {
        let Some(ui) = self.ui.upgrade() else { return };
        if self.choosing_file {
            return;
        }
        self.choosing_file = true;
        let dialog = rfd::AsyncFileDialog::new()
            .set_parent(&ui.window().window_handle())
            .set_title("Open PDF")
            .add_filter("PDF documents", &["pdf"])
            .add_filter("All files", &["*"])
            .pick_file();
        // The dialog runs on a thread of its own, so the window behind it stays alive.
        let waiting = slint::spawn_local(async {
            let file = dialog.await;
            with_app(|app| {
                app.choosing_file = false;
                if let Some(file) = file {
                    app.open(file.path().to_owned());
                }
            });
        });
        if waiting.is_err() {
            self.choosing_file = false;
        }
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
                Message::Opened {
                    generation,
                    document,
                } if generation == self.latest => {
                    self.opened(generation, *document);
                }
                Message::Failed {
                    generation,
                    name,
                    error,
                } if generation == self.latest => {
                    if let Some(ui) = self.ui.upgrade() {
                        ui.set_loading("".into());
                    }
                    self.show_error(&format!("Cannot open “{name}”"), &error.to_string());
                }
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
                    }
                }
                Message::Navigation {
                    generation,
                    navigation,
                } => {
                    if let Some(document) = self.document_of(generation) {
                        document.outline = Some(navigation.outline);
                        document.labels = navigation.labels;
                        self.show_labels();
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
                Message::Opened { .. } | Message::Failed { .. } => {}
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
        } else if self.news || !self.backlog.is_empty() {
            self.redraw();
        }
    }

    /// Returns the document if it was opened as number `generation`.
    fn document_of(&mut self, generation: u64) -> Option<&mut Opened> {
        self.document
            .as_mut()
            .filter(|(g, _)| *g == generation)
            .map(|(_, document)| document)
    }

    /// Shows new search results, thumbnails and the outline.
    fn show_news(&mut self) {
        if !std::mem::take(&mut self.news) {
            return;
        }
        if self.search.as_mut().is_some_and(Search::settle) {
            self.reveal_match();
        } else {
            self.show();
        }
    }

    /// Hands finished jobs to the viewer core, up to `budget` pixels of visible tiles.
    fn finish_jobs(&mut self, mut budget: u64) {
        let Some((_, document)) = &mut self.document else {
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

    fn opened(&mut self, generation: u64, document: Opened) {
        let Some(ui) = self.ui.upgrade() else { return };
        ui.set_document_name(document.name.as_str().into());
        ui.set_page_count(document.viewer.layout().pages().len() as i32);
        ui.set_has_document(true);
        ui.set_loading("".into());
        self.scroller = Scroller::default();
        self.tiles.clear();
        self.backlog.clear();
        self.sidebar.clear();
        self.set_search(None);
        self.search_from = None;
        self.navigation_asked = false;
        if let Some(old) = self.document.replace((generation, document)) {
            free(old);
        }
        self.show_labels();
        // The window may have changed since the document was asked for.
        self.fit_view();
        self.show();
    }

    fn show_labels(&self) {
        if let (Some(ui), Some((_, document))) = (self.ui.upgrade(), &self.document) {
            ui.set_labelled(!document.labels.is_plain());
        }
    }

    /// Reads outline and labels, and repeats the search if the search bar is still open.
    fn read_navigation(&mut self) {
        let Some(ui) = self.ui.upgrade() else { return };
        if let Some((_, document)) = &self.document {
            document.text.read_navigation();
        }
        if ui.get_find_open() && self.search.is_none() {
            self.find(&ui.get_find_text());
        }
    }

    /// Searches for what the user has typed; an empty text ends the search.
    pub fn find(&mut self, text: &str) {
        let Some(query) = SearchQuery::new(text) else {
            return self.end_search();
        };
        let anchor = self.search_anchor();
        let Some((_, document)) = &mut self.document else {
            return;
        };
        let id = document.text.search(query, anchor.page);
        let pages = document.viewer.layout().pages().len();
        self.set_search(Some(Search::new(id, pages, anchor)));
        self.show();
    }

    /// Returns where a new search begins: where the last one did or ended, or at
    /// the top of the view if the user has gone elsewhere since.
    fn search_anchor(&self) -> Anchor {
        if self.scroller.is_pinned()
            && let Some(anchor) = self.search_from
        {
            return anchor;
        }
        let Some((_, document)) = &self.document else {
            return Anchor::default();
        };
        let (layout, viewport) = (document.viewer.layout(), document.viewer.viewport());
        let top = layout.to_page(Point::new(viewport.x, viewport.y));
        let page = top.map_or(0, |p| p.page);
        // Nothing of the page may be left in view.
        let ends_above = layout
            .page(page)
            .is_some_and(|p| p.rect.bottom() <= viewport.y);
        if ends_above {
            return Anchor {
                page: page + 1,
                y: 0.0,
            };
        }
        Anchor {
            page,
            y: top.map_or(0.0, |p| p.y as f32),
        }
    }

    /// Moves on by this many matches, back if negative.
    pub fn find_step(&mut self, by: i32) {
        if let Some(search) = &mut self.search {
            search.step(i64::from(by));
            search.settle();
            // Even the same match again: the user may have scrolled away from it.
            self.reveal_match();
        }
    }

    fn end_search(&mut self) {
        if let Some((_, document)) = &self.document {
            document.text.stop_search();
        }
        self.set_search(None);
        self.show();
    }

    fn set_search(&mut self, search: Option<Search>) {
        if let Some(old) = std::mem::replace(&mut self.search, search) {
            free(old);
        }
    }

    /// Scrolls to the current match unless it is in view.
    fn reveal_match(&mut self) {
        let (Some((_, document)), Some(search)) = (&self.document, &self.search) else {
            return;
        };
        self.search_from = Some(search.next_anchor());
        let rects = search.current_rects().iter().copied();
        let area = rects.reduce(blatt_text::Rect::union);
        if let (Some(hit), Some(area)) = (search.current(), area) {
            let area = Rect::new(
                f64::from(area.x0),
                f64::from(area.y0),
                f64::from(area.width()),
                f64::from(area.height()),
            );
            let viewer = &document.viewer;
            let moved = self
                .scroller
                .reveal(viewer.layout(), viewer.viewport(), hit.page, area);
            self.move_to(moved);
        } else {
            self.show();
        }
    }

    /// Calls `f` with the sidebar and what it shows.
    fn with_sidebar<T>(
        &mut self,
        f: impl FnOnce(&mut Sidebar, sidebar::Contents) -> T,
    ) -> Option<T> {
        let (_, document) = self.document.as_mut()?;
        let (layout, viewport) = (document.viewer.layout(), document.viewer.viewport());
        let contents = sidebar::Contents {
            outline: document.outline.as_ref(),
            page: self.scroller.current_page(layout, viewport).unwrap_or(0),
            place: self.scroller.current_place(layout, viewport),
            thumbs: &mut document.thumbs,
            labels: &document.labels,
        };
        Some(f(&mut self.sidebar, contents))
    }

    fn show_sidebar(&mut self, ui: &MainWindow) {
        if !self.scroller.is_pinned() {
            self.sidebar.pin(None);
        }
        let jobs = self.with_sidebar(|sidebar, contents| sidebar.show(ui, contents));
        if let (Some(jobs), Some((_, document))) = (jobs, &self.document) {
            document.queue.replace_spare(jobs);
        }
    }

    fn list_wheel(&mut self, dy: f32) {
        let distance = -f64::from(dy * WHEEL_FACTOR * self.view.scale);
        let notch = dy.abs() >= NOTCH;
        self.with_sidebar(|sidebar, contents| sidebar.scroll_by(distance, &contents, notch));
        self.animate();
        self.show();
    }

    fn list_scroll_bar(&mut self, position: f32) {
        self.with_sidebar(|sidebar, contents| sidebar.scroll_bar(position, &contents));
        self.show();
    }

    fn list_key(&mut self, key: ListKey) {
        let Some((_, document)) = &mut self.document else {
            return;
        };
        let (layout, viewport) = (document.viewer.layout(), document.viewer.viewport());
        let page = self.scroller.current_page(layout, viewport).unwrap_or(0);
        let goal = self.sidebar.key(
            key,
            document.outline.as_mut(),
            &document.thumbs,
            page,
            layout.pages().len() as u32,
        );
        match goal {
            Some(Goal::Page(page)) => self.go_to_page(page),
            Some(Goal::Entry(entry)) => self.go_to_entry(entry),
            None => self.show(),
        }
    }

    fn toggle_entry(&mut self, entry: u32) {
        if let Some((_, document)) = &mut self.document
            && let Some(outline) = &mut document.outline
        {
            self.sidebar.toggle(entry, outline);
        }
        self.show();
    }

    /// Goes where an entry of the outline leads; one that leads nowhere opens or closes.
    fn go_to_entry(&mut self, entry: u32) {
        let Some((_, document)) = &self.document else {
            return;
        };
        let place = document
            .outline
            .as_ref()
            .and_then(|o| o.entry(entry))
            .and_then(|e| e.place);
        let Some(place) = place else {
            return self.toggle_entry(entry);
        };
        let viewer = &document.viewer;
        let moved =
            self.scroller
                .go_to_place(viewer.layout(), viewer.viewport(), place.page, place.at);
        self.sidebar.pin(Some(entry));
        self.search_from = None;
        self.move_to(moved);
    }

    fn show_error(&self, title: &str, text: &str) {
        if let Some(ui) = self.ui.upgrade() {
            ui.set_error_title(title.into());
            ui.set_error_text(text.into());
        }
    }

    /// Carries out a command from keyboard, menu or toolbar.
    pub fn run(&mut self, command: Command) {
        if command == Command::Open {
            return self.choose_file();
        }
        let Some((_, document)) = &self.document else {
            return;
        };
        let viewer = &document.viewer;
        let (layout, viewport) = (viewer.layout(), viewer.viewport());
        let page = self.scroller.current_page(layout, viewport).unwrap_or(0);
        let paged = self.zoom == ZoomMode::FitPage && scroll::page_fits(layout, viewport, page);
        let line = LINE * f64::from(self.view.scale);
        let screen = viewport.height * SCREEN;
        let sideways = layout.width() > viewport.width;
        match command {
            Command::Open
            | Command::EnterPage
            | Command::Find
            | Command::Leave
            | Command::ToggleSidebar => {}
            Command::FindNext => self.find_step(1),
            Command::FindPrevious => self.find_step(-1),
            Command::ZoomIn => self.set_zoom(zoom::step(viewer.zoom(), 1), None),
            Command::ZoomOut => self.set_zoom(zoom::step(viewer.zoom(), -1), None),
            Command::ActualSize => self.set_zoom(ZoomMode::Percent(100), None),
            Command::FitWidth => self.set_zoom(ZoomMode::FitWidth, None),
            Command::FitPage => self.set_zoom(ZoomMode::FitPage, None),
            Command::LineUp => self.scroll_by(0.0, -line, true),
            Command::LineDown => self.scroll_by(0.0, line, true),
            Command::LineLeft if sideways => self.scroll_by(-line, 0.0, true),
            Command::LineRight if sideways => self.scroll_by(line, 0.0, true),
            Command::LineLeft => self.go_to_page(page.saturating_sub(1)),
            Command::LineRight => self.go_to_page(page + 1),
            Command::ScreenUp if paged => self.go_to_page(page.saturating_sub(1)),
            Command::ScreenDown if paged => self.go_to_page(page + 1),
            Command::ScreenUp => self.scroll_by(0.0, -screen, true),
            Command::ScreenDown => self.scroll_by(0.0, screen, true),
            Command::Start => self.scroll_by(0.0, f64::MIN / 2.0, false),
            Command::End => self.scroll_by(0.0, f64::MAX / 2.0, false),
        }
    }

    /// Goes to the page whose label or number the user typed; anything else changes nothing.
    pub fn go_to(&mut self, text: &str) {
        let Some((_, document)) = &self.document else {
            return;
        };
        let count = document.viewer.layout().pages().len() as u32;
        if let Some(page) = document.labels.find(text, count) {
            self.go_to_page(page);
        }
    }

    fn go_to_page(&mut self, page: u32) {
        let Some((_, document)) = &self.document else {
            return;
        };
        let viewer = &document.viewer;
        if page as usize >= viewer.layout().pages().len() {
            return;
        }
        let moved = self
            .scroller
            .go_to_page(viewer.layout(), viewer.viewport(), page);
        self.sidebar.pin(None);
        self.search_from = None;
        self.move_to(moved);
    }

    fn wheel(&mut self, delta: (f32, f32), at: (f32, f32), ctrl: bool, shift: bool) {
        let scale = self.view.scale;
        if ctrl {
            let steps = self.wheel_zoom.add(delta.1);
            if steps != 0
                && let Some((_, document)) = &self.document
            {
                let mode = zoom::step(document.viewer.zoom(), steps);
                let anchor = Point::new(f64::from(at.0 * scale), f64::from(at.1 * scale));
                self.set_zoom(mode, Some(anchor));
            }
            return;
        }
        let (dx, dy) = if shift && delta.0 == 0.0 {
            (delta.1, 0.0)
        } else {
            delta
        };
        let distance = |d: f32| -f64::from(d * WHEEL_FACTOR * scale);
        let notch = dx.abs().max(dy.abs()) >= NOTCH;
        self.scroll_by(distance(dx), distance(dy), notch);
    }

    /// Scrolls by a distance in device pixels.
    pub fn scroll_by(&mut self, dx: f64, dy: f64, smooth: bool) {
        let Some((_, document)) = &self.document else {
            return;
        };
        let viewer = &document.viewer;
        let moved = self
            .scroller
            .scroll_by(viewer.layout(), viewer.viewport(), dx, dy, smooth);
        self.move_to(moved);
    }

    fn scroll_bar(&mut self, x: Option<f32>, y: Option<f32>) {
        let Some((_, document)) = &self.document else {
            return;
        };
        let (layout, viewport) = (document.viewer.layout(), document.viewer.viewport());
        let to = Point::new(
            x.map_or(viewport.x, |p| {
                Bar::offset(p, viewport.width, layout.width())
            }),
            y.map_or(viewport.y, |p| {
                Bar::offset(p, viewport.height, layout.height())
            }),
        );
        let moved = self.scroller.scroll_to(layout, viewport, to, false);
        self.move_to(moved);
    }

    /// Follows up on a call to the scroller: shows the new viewport or starts the animation.
    fn move_to(&mut self, viewport: Option<Rect>) {
        if let Some(viewport) = viewport
            && let Some((_, document)) = &mut self.document
        {
            let plan = document.viewer.set_viewport(viewport);
            document.queue.replace(plan.jobs);
        }
        self.animate();
        // Even without a movement the current page can change, see `Scroller::current_page`.
        self.show();
    }

    fn animate(&mut self) {
        if !self.scroller.is_active() && !self.sidebar.is_active() {
            self.animation.stop();
        } else if !self.animation.running() {
            self.last_step = Instant::now();
            self.animation.start(TimerMode::Repeated, TICK, || {
                with_app(|app| {
                    if app.frames_announced {
                        // The step itself waits for the frame, so its position fits the frame's time.
                        app.redraw();
                    } else {
                        app.step();
                    }
                });
            });
        }
    }

    fn step(&mut self) {
        let Some((_, document)) = &self.document else {
            return;
        };
        let now = Instant::now();
        let elapsed = now.duration_since(self.last_step);
        self.last_step = now;
        self.sidebar.advance(elapsed);
        let viewport = self.scroller.advance(document.viewer.viewport(), elapsed);
        self.move_to(viewport);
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
        if self.scroller.is_active() || self.sidebar.is_active() {
            self.step();
        }
    }

    /// Changes the zoom; `anchor` is the point of the view that stays in place.
    pub fn set_zoom(&mut self, mode: ZoomMode, anchor: Option<Point>) {
        self.zoom = mode;
        self.settings.zoom = mode;
        self.scroller.stop();
        let Some((_, document)) = &mut self.document else {
            return;
        };
        let viewer = &mut document.viewer;
        let viewport = viewer.viewport();
        let page = self
            .scroller
            .current_page(viewer.layout(), viewport)
            .unwrap_or(0);
        let Some(slot) = viewer.layout().page(page) else {
            return;
        };
        let zoom = mode.zoom(slot.size, self.view);
        let anchor =
            anchor.unwrap_or_else(|| Point::new(viewport.width / 2.0, viewport.height / 2.0));
        let mut plan = viewer.set_zoom(zoom, anchor);
        if let Some(fitted) = fitted_viewport(viewer, mode, page) {
            plan = viewer.set_viewport(fitted);
        }
        document.queue.replace(plan.jobs);
        // Everything moves anyway: the best moment for exact positions.
        let viewport = viewer.viewport();
        self.origin = Point::new(viewport.x, viewport.y);
        self.show();
    }

    /// Reads the size of the document view and adapts to it.
    fn view_changed(&mut self) {
        let Some(ui) = self.ui.upgrade() else { return };
        let sidebar_changed = self.sidebar.read_window(&ui);
        self.settings.sidebar_open = ui.get_sidebar_open();
        self.settings.sidebar_width = ui.get_sidebar_width();
        self.settings.sidebar_tab = match ui.get_sidebar_tab() {
            SidebarTab::Outline => Tab::Outline,
            SidebarTab::Thumbnails => Tab::Thumbnails,
        };
        let (width, height) = (ui.get_view_width(), ui.get_view_height());
        let now = view(
            f64::from(width).round(),
            f64::from(height).round(),
            ui.get_device_scale(),
        );
        // A minimized window has no size worth adapting to.
        if now == self.view || width < 1.0 || height < 1.0 {
            if sidebar_changed {
                self.show();
            }
            return;
        }
        self.view = now;
        self.settings.view = (now.width, now.height);
        self.settings.device_scale = now.scale;
        self.remember_window(&ui);
        self.fit_view();
        self.show();
    }

    /// Gives the document the current size of the view.
    fn fit_view(&mut self) {
        let Some((_, document)) = &mut self.document else {
            return;
        };
        let viewer = &mut document.viewer;
        if viewer.device_scale() != self.view.scale {
            viewer.set_device_scale(self.view.scale);
        }
        let old = viewer.viewport();
        let plan = viewer.set_viewport(viewer.layout().clamp_viewport(Rect::new(
            old.x + (old.width - self.view.width) / 2.0,
            old.y,
            self.view.width,
            self.view.height,
        )));
        document.queue.replace(plan.jobs);
        // Fitted pages follow the view, and the user may have zoomed while the
        // document was opening.
        let page = self
            .scroller
            .current_page(viewer.layout(), viewer.viewport());
        let size = page.and_then(|p| viewer.layout().page(p)).map(|p| p.size);
        if size.is_some_and(|size| self.zoom.zoom(size, self.view) != viewer.zoom()) {
            let top = Point::new(self.view.width / 2.0, 0.0);
            self.set_zoom(self.zoom, Some(top));
        }
    }

    /// Brings the window in line with the viewer core.
    fn show(&mut self) {
        let Some(ui) = self.ui.upgrade() else { return };
        let Some((_, document)) = &mut self.document else {
            return;
        };
        let viewer = &mut document.viewer;
        let viewport = viewer.viewport();
        let far = |a: f64, b: f64| (a - b).abs() > MAX_DISTANCE;
        if far(viewport.x, self.origin.x) || far(viewport.y, self.origin.y) {
            self.origin = Point::new(viewport.x, viewport.y);
        }
        let origin = self.origin;

        let frame = viewer.frame();
        let _uploads = self.tiles.show(&frame, origin);
        #[cfg(feature = "bench")]
        if let Some(bench) = &mut self.bench {
            bench.shown(&frame, viewport, _uploads);
            if let Some(search) = &self.search {
                bench.searched(search.current().is_some(), search.is_finished());
            }
        }
        // Images leave the window as soon as they are out of view, so there is nothing to free.
        viewer.drain_evicted();

        let pages = frame.pages.iter().map(|p| {
            Area::from(Rect::new(
                p.rect.x - origin.x,
                p.rect.y - origin.y,
                p.rect.width,
                p.rect.height,
            ))
        });
        if !self.pages.iter().eq(pages.clone()) {
            self.pages.set_vec(pages.collect::<Vec<_>>());
        }
        ui.set_origin_x((origin.x - viewport.x) as f32);
        ui.set_origin_y((origin.y - viewport.y) as f32);

        let layout = viewer.layout();
        let (x, y) = (
            Bar::new(viewport.x, viewport.width, layout.width()),
            Bar::new(viewport.y, viewport.height, layout.height()),
        );
        ui.set_scroll_x(x.position);
        ui.set_scroll_y(y.position);
        ui.set_share_x(x.size);
        ui.set_share_y(y.size);
        let page = self.scroller.current_page(layout, viewport).unwrap_or(0);
        ui.set_page(page as i32 + 1);
        ui.set_page_label(document.labels.of(page).into());
        ui.set_page_scale(layout.scale());
        let scene = Scene {
            pages: &frame.pages,
            viewport,
            scale: layout.scale(),
            origin,
        };
        self.highlights.show(&ui, self.search.as_ref(), &scene);
        let status = self.search.as_ref().map(Search::status);
        ui.set_find_status(status.unwrap_or_default().into());
        ui.set_has_match(self.search.as_ref().is_some_and(|s| s.current().is_some()));
        ui.set_outline_loading(document.outline.is_none());
        let entries = document.outline.as_ref().map_or(0, |o| o.len());
        ui.set_outline_count(entries as i32);
        ui.set_zoom_percent(zoom::percent(viewer.zoom()) as i32);
        ui.set_fits_width(self.zoom == ZoomMode::FitWidth);
        ui.set_fits_page(self.zoom == ZoomMode::FitPage);
        self.show_sidebar(&ui);

        if frame.complete && !std::mem::replace(&mut self.navigation_asked, true) {
            Timer::single_shot(NAVIGATION_DELAY, || with_app(App::read_navigation));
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
        self.settings
    }

    /// Returns the viewer core of the open document.
    #[cfg(feature = "bench")]
    pub fn viewer(&self) -> Option<&Viewer> {
        self.document.as_ref().map(|(_, d)| &d.viewer)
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
            check.highlights(self.highlights.forms());
            check.frame(_api, &expected);
        }
    }

    /// Shows a tab of the sidebar, or hides the sidebar.
    #[cfg(feature = "bench")]
    pub fn open_sidebar(&mut self, tab: Option<SidebarTab>) {
        if let Some(ui) = self.ui.upgrade() {
            ui.set_sidebar_open(tab.is_some());
            ui.set_sidebar_tab(tab.unwrap_or_default());
        }
        self.view_changed();
    }

    /// Draws what the window should show, as far as that is known.
    #[cfg(feature = "pixel-check")]
    fn expected_picture(&mut self) -> Option<crate::check::Expected> {
        /// Logical pixels at the right and lower edge that belong to the scroll bars.
        const SCROLL_BAR: f64 = 14.0;

        let ui = self.ui.upgrade()?;
        let (_, document) = self.document.as_mut()?;
        let rgb = |c: slint::Color| [c.red(), c.green(), c.blue()];
        let theme = ui.global::<crate::ui::Theme>();
        let size = ui.window().size();
        let mut out = crate::check::Expected::new(size.width as usize, size.height as usize);

        // What a page covers beyond its area.
        let shadow = f64::from(self.view.scale).ceil();
        let clip = Rect::new(
            f64::from(ui.get_view_x()).round(),
            f64::from(ui.get_view_y()).round(),
            self.view.width,
            self.view.height,
        );
        let viewport = document.viewer.viewport();
        let frame = document.viewer.frame();
        let in_window = |r: Rect| Rect {
            x: r.x - viewport.x + clip.x,
            y: r.y - viewport.y + clip.y,
            ..r
        };
        out.fill(clip, clip, rgb(theme.get_desk()));
        for page in &frame.pages {
            out.ignore(in_window(page.rect.inflate(shadow, shadow)));
            out.fill(in_window(page.rect), clip, [255; 3]);
        }
        for tile in &frame.tiles {
            out.tile(tile, in_window(tile.dst), clip);
        }
        let hits = |page| self.search.as_ref().and_then(|s| s.matches(page));
        for page in &frame.pages {
            let scale = document.viewer.scale();
            let area = |r: &blatt_text::Rect| {
                let on_page = crate::strips::on_pixels(r, scale);
                in_window(Rect {
                    x: page.rect.x + on_page.x,
                    y: page.rect.y + on_page.y,
                    ..on_page
                })
            };
            let mut mark = |r: Rect, color: slint::Color| {
                let Some(on_page) = clip.intersection(&in_window(page.rect)) else {
                    return;
                };
                out.blend(r, on_page, rgb(color), f32::from(color.alpha()) / 255.0);
            };
            let current = self.search.as_ref().and_then(Search::current);
            let current = current.filter(|hit| hit.page == page.index);
            if let Some(matches) = hits(page.index) {
                let skip = current.map_or(0..0, |hit| matches.match_range(hit.index));
                for (i, r) in matches.rects().iter().enumerate() {
                    if !skip.contains(&i) {
                        mark(area(r), theme.get_hit());
                    }
                }
            }
            if current.is_some() {
                let rects = self.search.as_ref().map_or(&[][..], Search::current_rects);
                rects
                    .iter()
                    .for_each(|r| mark(area(r), theme.get_current_hit()));
                // Only the frame is left out, whose rounded corners are hard to predict.
                let frame = (2.0 * f64::from(self.view.scale)).ceil() + 1.0;
                for r in rects.iter().map(area) {
                    let outer = r.inflate(frame, frame);
                    for side in [
                        Rect::new(outer.x, outer.y, outer.width, frame),
                        Rect::new(outer.x, r.bottom(), outer.width, frame),
                        Rect::new(outer.x, outer.y, frame, outer.height),
                        Rect::new(r.right(), outer.y, frame, outer.height),
                    ] {
                        out.ignore_within(side, clip);
                    }
                }
            }
        }

        let list = Rect::new(
            f64::from(ui.get_list_x()).round(),
            f64::from(ui.get_list_y()).round(),
            f64::from(ui.get_list_width()).round(),
            f64::from(ui.get_list_height()).round(),
        );
        let offset = self.sidebar.thumb_offset();
        for page in self.sidebar.pictured_pages() {
            if let (Some(cell), Some(picture)) =
                (document.thumbs.cell(page), document.thumbs.picture(page))
            {
                let area = Rect {
                    x: cell.image.x + list.x,
                    y: cell.image.y + list.y - offset,
                    ..cell.image
                };
                out.image(
                    area,
                    list,
                    picture.pixels.as_bytes(),
                    picture.width as usize,
                );
            }
        }

        let bar = (SCROLL_BAR * f64::from(self.view.scale)).ceil();
        out.ignore(Rect::new(list.right() - bar, list.y, bar, list.height));
        out.ignore(Rect::new(clip.right() - bar, clip.y, bar, clip.height));
        out.ignore(Rect::new(clip.x, clip.bottom() - bar, clip.width, bar));
        Some(out)
    }
}

/// Returns where the view belongs after fitting a page, or `None` for fixed zooms.
fn fitted_viewport(viewer: &Viewer, mode: ZoomMode, page: u32) -> Option<Rect> {
    let (layout, viewport) = (viewer.layout(), viewer.viewport());
    let origin = scroll::page_origin(layout, viewport, page)?;
    let y = match mode {
        ZoomMode::Percent(_) => return None,
        ZoomMode::FitWidth => viewport.y,
        ZoomMode::FitPage => origin.y,
    };
    Some(layout.clamp_viewport(Rect {
        x: origin.x,
        y,
        ..viewport
    }))
}
