//! GUI spike, parts 2 and 3: Slint with tiled rendering while scrolling and zooming.
//!
//! hayro renders pages in large calls (1024 px) on worker threads; the UI
//! shows them as smaller GPU tiles (256 px). Only tiles near the viewport are
//! requested, and a memory budget evicts the rest. Zooming first scales the
//! existing tiles and then replaces them with sharp ones.
//!
//! Part 3 adds start strategies (`--start`), an optional coarse page image
//! under the tiles (`--coarse`), separate raster threads for visible tiles
//! (`--visible-raster`) and per-zoom measurements of how fast the view sharpens.
//!
//! ```text
//! tiles [--bench | --startup] [--start serial|async|eager] [--require-gl] [--frame-hook] [--workers N]
//!       [--raster-threads N] [--visible-raster N] [--coarse ZOOM] [--order center|scan]
//!       [--render-edge PX] [--gpu-edge PX] [--budget-mb MB] [--prefetch fixed|motion]
//!       [--lookahead-s S] [--speed PX_PER_S] [--hz HZ] [--window WxH] [--snapshot DIR] [FILE]
//! ```

#[path = "../../../shared/spike.rs"]
mod spike;

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex, mpsc};
use std::time::{Duration, Instant};

use blatt_render::{CancelToken, Priority, Renderer, Size, Tile, TileGrid, TileRequest};
use blatt_render_hayro::HayroRenderer;
use slint::winit_030::{EventResult, WinitWindowAccessor, winit};
use slint::{
    ComponentHandle, Image, Model, ModelRc, Rgba8Pixel, SharedPixelBuffer, Timer, TimerMode,
    VecModel,
};

slint::slint! {
    #[edition = "1.19"]
    import { Button } from "std-widgets.slint";

    // Positions are physical pixels, so tiles map 1:1 to screen pixels at any display scaling.
    export struct PageRect { x: float, y: float, w: float, h: float }
    export struct TileItem { img: image, x: float, y: float, w: float, h: float }

    export component MainWindow inherits Window {
        title: "Blatt GUI-Spike 3 (Slint, Kacheln)";
        preferred-width: 1000px;
        preferred-height: 900px;

        in property <[PageRect]> pages;
        in property <[TileItem]> coarse;
        in property <[TileItem]> tiles;
        in property <float> doc-width;
        in property <float> doc-height;
        in property <string> status;
        in-out property <length> view-x <=> flick.content-x;
        in-out property <length> view-y <=> flick.content-y;
        out property <length> view-width: flick.width;
        out property <length> view-height: flick.height;
        callback zoom(int);

        VerticalLayout {
            HorizontalLayout {
                padding: 8px;
                spacing: 8px;
                alignment: start;
                Button { text: "Zoom −"; clicked => { root.zoom(-1); } }
                Button { text: "Zoom +"; clicked => { root.zoom(1); } }
                Text { text: root.status; vertical-alignment: center; }
            }
            flick := Flickable {
                content-width: root.doc-width * 1phx;
                content-height: root.doc-height * 1phx;
                Rectangle { width: root.doc-width * 1phx; height: root.doc-height * 1phx; background: #d9dade; }
                for p in root.pages: Rectangle { x: p.x * 1phx; y: p.y * 1phx; width: p.w * 1phx; height: p.h * 1phx; background: white; }
                for c in root.coarse: Image { x: c.x * 1phx; y: c.y * 1phx; width: c.w * 1phx; height: c.h * 1phx; source: c.img; }
                for t in root.tiles: Image { x: t.x * 1phx; y: t.y * 1phx; width: t.w * 1phx; height: t.h * 1phx; source: t.img; }
            }
        }
    }
}

/// Scales in pixels per PDF point; 1.5 is the starting zoom.
const ZOOMS: [f32; 8] = [0.75, 1.0, 1.25, 1.5, 1.875, 2.344, 2.93, 3.66];
const START_ZOOM: usize = 3;
/// Zoom index of the coarse page images, which belong to no zoom step.
const COARSE: usize = usize::MAX;
const MARGIN: f32 = 16.0;
/// Below this speed (physical px/s) the view counts as resting and prefetches evenly.
const MOVING: f32 = 200.0;
/// Time constant of the velocity smoothing, in seconds.
const VELOCITY_TAU: f32 = 0.1;
/// Sample grid over the viewport for measuring how much of it is sharp, blurry or white.
const SAMPLES: (usize, usize) = (32, 18);

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Prefetch {
    /// One viewport above and below, ordered by distance to the center.
    Fixed,
    /// Extends ahead in scroll direction by the distance covered within the lookahead time.
    Motion,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Start {
    /// As in part 2: open the document, then create the window, then start rendering.
    Serial,
    /// Create the window first; the render threads open the document in parallel.
    Async,
    /// Like `Async`, and the first page is rendered before the window has a size.
    Eager,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Order {
    /// Visible tiles nearest to the viewport center first.
    Center,
    /// Visible tiles in reading order, top left first.
    Scan,
}

struct Opts {
    file: PathBuf,
    bench: bool,
    /// Quits as soon as the first view is sharp; for repeated start measurements.
    startup: bool,
    start: Start,
    workers: usize,
    raster_threads: u16,
    /// Raster threads for visible tiles; each worker opens a second document when it differs.
    visible_raster: u16,
    /// Zoom of a whole-page image shown under the tiles; 0 disables it.
    coarse: f32,
    order: Order,
    render_edge: u32,
    gpu_edge: u32,
    budget: usize,
    prefetch: Prefetch,
    /// How far ahead to prefetch while scrolling, as time at the current speed.
    lookahead: f32,
    speed: f32,
    hz: f64,
    /// Saves window images at fixed points of the benchmark; distorts the timings.
    snapshot: Option<PathBuf>,
    /// Times frames via winit events; Skia calls the rendering notifier only with OpenGL.
    frame_hook: bool,
    /// Requests desktop OpenGL, which skips Slint's OpenGL probe (a hidden window and context).
    require_gl: bool,
    /// Window size in logical pixels; CPU renderers pay per pixel.
    window: Option<(f32, f32)>,
}

impl Opts {
    fn parse() -> Result<Self, String> {
        let mut o = Self {
            file: Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("../../target/spike/synthetic/text-100.pdf"),
            bench: false,
            startup: false,
            start: Start::Eager,
            workers: 2,
            raster_threads: 2,
            visible_raster: 0,
            coarse: 0.0,
            order: Order::Center,
            render_edge: 1024,
            gpu_edge: 256,
            budget: 256 << 20,
            // Measured: motion-aware prefetch never filled a gap the fixed one left, but cost 25 % more renders.
            prefetch: Prefetch::Fixed,
            lookahead: 0.6,
            speed: 3000.0,
            hz: 120.0,
            snapshot: None,
            frame_hook: false,
            require_gl: false,
            window: None,
        };
        let mut visible_raster = None;
        let mut it = std::env::args().skip(1);
        while let Some(arg) = it.next() {
            let mut value = || it.next().ok_or_else(|| format!("{arg} needs a value"));
            let num = |v: String| v.parse::<f64>().map_err(|e| format!("{arg}: {e}"));
            match arg.as_str() {
                "--bench" => o.bench = true,
                "--startup" => o.startup = true,
                "--frame-hook" => o.frame_hook = true,
                "--require-gl" => o.require_gl = true,
                "--window" => {
                    let v = value()?;
                    let (w, h) = v
                        .split_once('x')
                        .ok_or_else(|| format!("{arg}: expected WxH"))?;
                    o.window = Some((num(w.into())? as f32, num(h.into())? as f32));
                }
                "--start" => {
                    o.start = match value()?.as_str() {
                        "serial" => Start::Serial,
                        "async" => Start::Async,
                        "eager" => Start::Eager,
                        other => return Err(format!("unknown start mode {other}")),
                    }
                }
                "--workers" => o.workers = num(value()?)?.max(1.0) as usize,
                "--raster-threads" => o.raster_threads = num(value()?)? as u16,
                "--visible-raster" => visible_raster = Some(num(value()?)? as u16),
                "--coarse" => o.coarse = num(value()?)? as f32,
                "--order" => {
                    o.order = match value()?.as_str() {
                        "center" => Order::Center,
                        "scan" => Order::Scan,
                        other => return Err(format!("unknown order {other}")),
                    }
                }
                "--render-edge" => o.render_edge = num(value()?)? as u32,
                "--gpu-edge" => o.gpu_edge = num(value()?)?.max(16.0) as u32,
                "--budget-mb" => o.budget = (num(value()?)? as usize) << 20,
                "--speed" => o.speed = num(value()?)? as f32,
                "--hz" => o.hz = num(value()?)?,
                "--snapshot" => o.snapshot = Some(PathBuf::from(value()?)),
                "--prefetch" => {
                    o.prefetch = match value()?.as_str() {
                        "fixed" => Prefetch::Fixed,
                        "motion" => Prefetch::Motion,
                        other => return Err(format!("unknown prefetch mode {other}")),
                    }
                }
                "--lookahead-s" => o.lookahead = num(value()?)? as f32,
                _ => o.file = PathBuf::from(arg),
            }
        }
        o.visible_raster = visible_raster.unwrap_or(o.raster_threads);
        Ok(o)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
struct Key {
    zoom: usize,
    /// Display scale in thousandths: tiles rendered for a guessed scale must not pass for real ones.
    dpr: u32,
    page: u32,
    col: u32,
    row: u32,
}

#[derive(Clone, Copy)]
struct Job {
    key: Key,
    req: TileRequest,
}

/// Work shared with the render threads. The UI replaces the pending list
/// whenever the view changes, which drops jobs that are no longer needed.
#[derive(Default)]
struct Queue {
    jobs: Mutex<Jobs>,
    ready: Condvar,
}

#[derive(Default)]
struct Jobs {
    pending: Vec<Job>,
    in_flight: HashSet<Key>,
    /// Renders currently on a render thread; `in_flight` also holds results not yet taken by the UI.
    running: HashSet<Key>,
    /// Zoom of the latest zoom change, and when a render of it first started.
    target_zoom: usize,
    target_started: Option<Instant>,
}

impl Queue {
    fn replace(&self, jobs: Vec<Job>) {
        let mut j = self.jobs.lock().expect("queue poisoned");
        let keep: Vec<Job> = jobs
            .into_iter()
            .filter(|job| !j.in_flight.contains(&job.key))
            .collect();
        j.pending = keep;
        drop(j);
        self.ready.notify_all();
    }

    /// Queues jobs before the UI has asked for anything, e.g. the first page at start.
    fn seed(&self, jobs: Vec<Job>) {
        let mut j = self.jobs.lock().expect("queue poisoned");
        if j.pending.is_empty() && j.in_flight.is_empty() {
            j.pending = jobs;
        }
        drop(j);
        self.ready.notify_all();
    }

    fn next(&self) -> Job {
        let mut j = self.jobs.lock().expect("queue poisoned");
        loop {
            if !j.pending.is_empty() {
                let job = j.pending.remove(0);
                j.in_flight.insert(job.key);
                j.running.insert(job.key);
                if job.key.zoom == j.target_zoom && j.target_started.is_none() {
                    j.target_started = Some(Instant::now());
                }
                return job;
            }
            j = self.ready.wait(j).expect("queue poisoned");
        }
    }

    fn finished(&self, key: Key) {
        self.jobs
            .lock()
            .expect("queue poisoned")
            .running
            .remove(&key);
    }

    // Called on the UI thread after the tile is in the cache, so the key is never missing from both.
    fn done(&self, key: Key) {
        self.jobs
            .lock()
            .expect("queue poisoned")
            .in_flight
            .remove(&key);
    }

    fn outstanding(&self) -> usize {
        let j = self.jobs.lock().expect("queue poisoned");
        j.pending.len() + j.in_flight.len()
    }

    /// Starts timing a zoom change; returns how many renders of other zooms are still running.
    fn retarget(&self, zoom: usize) -> usize {
        let mut j = self.jobs.lock().expect("queue poisoned");
        j.target_zoom = zoom;
        j.target_started = None;
        j.running.iter().filter(|k| k.zoom != zoom).count()
    }

    fn target_started(&self) -> Option<Instant> {
        self.jobs.lock().expect("queue poisoned").target_started
    }
}

/// Results of the render threads for the UI thread.
enum Msg {
    /// Page sizes and when they were known, in ms after start.
    Sizes(Vec<Size>, f64),
    Tile(Key, Tile, f64),
    Failed(Key),
}

/// Hands render results to the UI thread.
#[derive(Clone)]
struct Outbox {
    tx: mpsc::Sender<Msg>,
    ui_ready: Arc<AtomicBool>,
}

impl Outbox {
    fn send(&self, msg: Msg) {
        let _ = self.tx.send(msg);
        // Before the UI exists there is no event loop to wake; `main` drains the channel once it does.
        if self.ui_ready.load(Ordering::Acquire) {
            let _ = slint::invoke_from_event_loop(|| with_state(State::drain));
        }
    }
}

/// Where one GPU tile sits on its page, in pixels at the zoom of its render key.
#[derive(Clone, Copy)]
struct Row {
    key: Key,
    px: f32,
    py: f32,
    w: f32,
    h: f32,
}

#[derive(Default)]
struct Phase {
    name: &'static str,
    stats: spike::FrameStats,
    frames: usize,
    /// Frames before the view was first complete in this phase, e.g. after a zoom change.
    startup: usize,
    /// Frames with a missing visible tile after that: the prefetch fell behind.
    incomplete: usize,
    settled: bool,
}

/// How one zoom change sharpened, in ms after the change.
struct ZoomEvent {
    label: String,
    start: Instant,
    /// Renders of other zooms still running when the zoom changed.
    busy: usize,
    first_frame: Option<f64>,
    /// First frame with a sharp tile under the viewport center.
    center: Option<f64>,
    /// First frame without white areas on any page.
    no_white: Option<f64>,
    sharp: Option<f64>,
    /// From the change until the first render of the new zoom started.
    wait: Option<f64>,
    white_frames: usize,
    frames: usize,
    max_white: f32,
    superseded: bool,
    /// Time the UI thread spent applying the zoom: layout and moving every tile.
    ui_ms: f64,
}

/// Share of viewport samples on pages that are sharp, blurry or white.
#[derive(Default, Clone, Copy)]
struct Coverage {
    on_page: usize,
    sharp: usize,
    white: usize,
    center_sharp: bool,
}

enum Step {
    Warmup,
    ScrollCold { start: Instant, y0: f32 },
    Zoom { start: Instant, applied: usize },
    ScrollZoomed { start: Instant, y0: f32 },
    ScrollFast { start: Instant, y0: f32 },
    RapidZoom { start: Instant, applied: usize },
    Finished,
}

/// Start times in ms, recorded once each.
#[derive(Default)]
struct StartTimes {
    component: Option<f64>,
    document: Option<f64>,
    surface: Option<f64>,
    window: Option<f64>,
    first_frame: Option<f64>,
    first_content: Option<f64>,
    first_sharp: Option<f64>,
}

struct State {
    opts: Opts,
    ui: slint::Weak<MainWindow>,
    /// Physical pixels per logical pixel; layout and rendering use physical pixels.
    dpr: f32,
    sizes: Vec<Size>,
    zoom: usize,
    layout: Vec<PageRect>,
    doc_w: f32,
    doc_h: f32,
    view: (f32, f32, f32, f32),
    visible: Vec<Key>,
    cache: HashMap<Key, usize>,
    bytes: usize,
    peak_bytes: usize,
    rows: Vec<Row>,
    peak_rows: usize,
    model: Rc<VecModel<TileItem>>,
    coarse_pages: Vec<u32>,
    coarse_model: Rc<VecModel<TileItem>>,
    coarse_bytes: usize,
    queue: Arc<Queue>,
    render_ms: Vec<f64>,
    times: StartTimes,
    zoom_event: Option<ZoomEvent>,
    zoom_events: Vec<ZoomEvent>,
    phases: Vec<Phase>,
    step: Option<Step>,
    status: String,
    snapped: HashSet<&'static str>,
    /// Smoothed scroll speed in physical px/s, positive downwards.
    velocity: f32,
    last_motion: Option<(Instant, f32)>,
    direction: i8,
    quit: bool,
    inbox: mpsc::Receiver<Msg>,
}

thread_local! {
    static STATE: RefCell<Option<Rc<RefCell<State>>>> = const { RefCell::new(None) };
}

fn with_state(f: impl FnOnce(&mut State)) {
    STATE.with(|s| {
        if let Some(state) = s.borrow().as_ref() {
            f(&mut state.borrow_mut());
        }
    });
}

/// Like [`with_state`], but skips the call if the state is already borrowed.
///
/// `take_snapshot` renders synchronously from inside a state method; those
/// frames must not be counted anyway.
fn try_with_state(f: impl FnOnce(&mut State)) {
    STATE.with(|s| {
        if let Some(state) = s.borrow().as_ref()
            && let Ok(mut state) = state.try_borrow_mut()
        {
            f(&mut state);
        }
    });
}

fn dpr_key(dpr: f32) -> u32 {
    (dpr * 1000.0).round() as u32
}

/// Where the display scale of the last run is kept; a real app stores it with the window geometry.
fn dpr_hint_path() -> PathBuf {
    std::env::temp_dir().join("blatt-spike-dpr.txt")
}

fn dpr_hint() -> f32 {
    std::fs::read_to_string(dpr_hint_path())
        .ok()
        .and_then(|s| s.trim().parse().ok())
        .unwrap_or(1.0)
}

fn main() {
    spike::mark_start();
    let opts = Opts::parse().unwrap_or_else(|e| fail(&e));
    let queue = Arc::new(Queue::default());
    let (tx, inbox) = mpsc::channel();
    let outbox = Outbox {
        tx,
        ui_ready: Arc::new(AtomicBool::new(false)),
    };

    let mut sizes = Vec::new();
    let mut document_ms = None;
    if opts.start == Start::Serial {
        let data = read(&opts.file);
        // Each render thread opens its own copy: a hayro document lives on one thread.
        let probe = HayroRenderer::new();
        let doc = probe
            .open(Arc::clone(&data))
            .unwrap_or_else(|e| fail(&e.to_string()));
        sizes = page_sizes(&probe, &doc);
        drop(doc);
        document_ms = Some(spike::since_start_ms());
        spawn_workers(WorkerOpts::from(&opts), data, &queue, &outbox, None, false);
    } else {
        let eager = (opts.start == Start::Eager).then(|| {
            let dpr = dpr_hint();
            (ZOOMS[START_ZOOM] * dpr, dpr_key(dpr))
        });
        let file = opts.file.clone();
        let (queue, outbox) = (Arc::clone(&queue), outbox.clone());
        let worker_opts = WorkerOpts::from(&opts);
        std::thread::spawn(move || {
            let data = read(&file);
            spawn_workers(worker_opts, data, &queue, &outbox, eager, true);
        });
    }

    if opts.require_gl {
        // The price: no fallback to another renderer if the driver lacks OpenGL 2.0.
        slint::BackendSelector::new()
            .require_opengl()
            .select()
            .unwrap_or_else(|e| fail(&e.to_string()));
    }
    let ui = MainWindow::new().unwrap_or_else(|e| fail(&e.to_string()));
    if let Some((w, h)) = opts.window {
        ui.window().set_size(slint::LogicalSize::new(w, h));
    }
    let component_ms = spike::since_start_ms();
    println!("window created after {component_ms:.0} ms");
    outbox.ui_ready.store(true, Ordering::Release);

    let model = Rc::new(VecModel::<TileItem>::default());
    ui.set_tiles(ModelRc::from(model.clone()));
    let coarse_model = Rc::new(VecModel::<TileItem>::default());
    ui.set_coarse(ModelRc::from(coarse_model.clone()));
    let bench = opts.bench;
    let frame_hook = opts.frame_hook;
    let serial = opts.start == Start::Serial;
    let state = Rc::new(RefCell::new(State {
        // Part 2 started from the scale before the window existed (1.0) and re-rendered after the first tick.
        dpr: if serial {
            ui.window().scale_factor()
        } else {
            dpr_hint()
        },
        opts,
        ui: ui.as_weak(),
        sizes: Vec::new(),
        zoom: START_ZOOM,
        layout: Vec::new(),
        doc_w: 0.0,
        doc_h: 0.0,
        view: (0.0, 0.0, 0.0, 0.0),
        visible: Vec::new(),
        cache: HashMap::new(),
        bytes: 0,
        peak_bytes: 0,
        rows: Vec::new(),
        peak_rows: 0,
        model,
        coarse_pages: Vec::new(),
        coarse_model,
        coarse_bytes: 0,
        queue,
        render_ms: Vec::new(),
        times: StartTimes {
            component: Some(component_ms),
            ..StartTimes::default()
        },
        zoom_event: None,
        zoom_events: Vec::new(),
        phases: Vec::new(),
        step: bench.then_some(Step::Warmup),
        status: String::new(),
        snapped: HashSet::new(),
        velocity: 0.0,
        last_motion: None,
        direction: 0,
        quit: false,
        inbox,
    }));
    if serial {
        let mut s = state.borrow_mut();
        s.times.document = document_ms;
        s.load(sizes);
    }
    STATE.with(|s| *s.borrow_mut() = Some(state));
    // Whatever the render threads finished while the UI was built goes into the very first frame,
    // which Slint draws before the window becomes visible and before any queued event runs.
    with_state(State::drain);

    let weak = ui.as_weak();
    ui.on_zoom(move |delta| {
        let Some(ui) = weak.upgrade() else { return };
        with_state(|s| {
            let z = s
                .zoom
                .saturating_add_signed(delta as isize)
                .min(ZOOMS.len() - 1);
            s.set_zoom(&ui, z, "manual");
        });
    });

    let notifier = if frame_hook {
        Err(slint::SetRenderingNotifierError::Unsupported)
    } else {
        ui.window().set_rendering_notifier(move |state, _| {
            let now = Instant::now();
            match state {
                slint::RenderingState::RenderingSetup => {
                    try_with_state(|s| {
                        s.times.surface.get_or_insert(spike::since_start_ms());
                    });
                }
                // Creating the GPU context takes far longer than rendering the first page; whatever
                // finished in the meantime still makes it into the first frame.
                slint::RenderingState::BeforeRendering => try_with_state(|s| {
                    if s.times.first_frame.is_none() {
                        s.drain();
                    }
                }),
                slint::RenderingState::AfterRendering => try_with_state(|s| s.on_frame(now)),
                _ => {}
            }
        })
    };
    let hooked = notifier.is_err();
    if let Err(e) = notifier {
        eprintln!("rendering notifier unavailable ({e:?}), timing frames via winit events");
    }
    // Slint draws the first frame into the hidden window and shows it afterwards; the first
    // window event after that frame marks when it is on screen.
    ui.window().on_winit_window_event(move |_, event| {
        try_with_state(|s| {
            if s.times.first_frame.is_some() {
                s.times.window.get_or_insert(spike::since_start_ms());
            }
        });
        if std::env::var_os("TILES_EVENTS").is_some() {
            let name = format!("{event:?}");
            println!(
                "{:.0} ms {}",
                spike::since_start_ms(),
                &name[..name.len().min(60)]
            );
        }
        match event {
            // Without a notifier, the next event loop turn comes right after the frame was presented.
            winit::event::WindowEvent::RedrawRequested if hooked => {
                let _ = slint::invoke_from_event_loop(|| {
                    try_with_state(|s| s.on_frame(Instant::now()));
                });
            }
            _ => {}
        }
        EventResult::Propagate
    });

    // Polls the scroll position and drives the benchmark; Slint redraws at most once per refresh.
    let timer = Timer::default();
    let weak = ui.as_weak();
    timer.start(TimerMode::Repeated, Duration::from_millis(4), move || {
        let Some(ui) = weak.upgrade() else { return };
        with_state(|s| s.tick(Instant::now(), &ui));
    });

    ui.run().unwrap_or_else(|e| fail(&e.to_string()));
}

fn read(file: &Path) -> Arc<[u8]> {
    std::fs::read(file)
        .unwrap_or_else(|e| fail(&format!("{}: {e}", file.display())))
        .into()
}

fn page_sizes(renderer: &HayroRenderer, doc: &blatt_render_hayro::HayroDoc) -> Vec<Size> {
    (0..renderer.page_count(doc))
        .map(|p| {
            renderer
                .page_size(doc, p)
                .unwrap_or_else(|e| fail(&e.to_string()))
        })
        .collect()
}

#[derive(Clone, Copy)]
struct WorkerOpts {
    workers: usize,
    raster_threads: u16,
    visible_raster: u16,
    render_edge: u32,
}

impl From<&Opts> for WorkerOpts {
    fn from(o: &Opts) -> Self {
        Self {
            workers: o.workers,
            raster_threads: o.raster_threads,
            visible_raster: o.visible_raster,
            render_edge: o.render_edge,
        }
    }
}

/// Starts the render threads.
///
/// With `report`, the first thread to open the document sends its page
/// sizes; with `eager` (scale and display-scale key) it also queues the first
/// page before the UI knows its viewport.
fn spawn_workers(
    opts: WorkerOpts,
    data: Arc<[u8]>,
    queue: &Arc<Queue>,
    outbox: &Outbox,
    eager: Option<(f32, u32)>,
    report: bool,
) {
    let reported = Arc::new(AtomicBool::new(!report));
    for _ in 0..opts.workers {
        let (data, queue, outbox, reported) = (
            Arc::clone(&data),
            Arc::clone(queue),
            outbox.clone(),
            Arc::clone(&reported),
        );
        std::thread::spawn(move || {
            let renderer = HayroRenderer::with_raster_threads(opts.raster_threads);
            let Ok(doc) = renderer.open(Arc::clone(&data)) else {
                return;
            };
            if !reported.swap(true, Ordering::AcqRel) {
                let sizes = page_sizes(&renderer, &doc);
                let first = sizes.first().copied();
                // Sent before any tile, so the UI has a layout when the first one arrives.
                outbox.send(Msg::Sizes(sizes, spike::since_start_ms()));
                if let (Some((scale, dpr)), Some(size)) = (eager, first) {
                    queue.seed(first_page_jobs(size, scale, dpr, opts.render_edge));
                }
            }
            let fast = (opts.visible_raster != opts.raster_threads)
                .then(|| {
                    let r = HayroRenderer::with_raster_threads(opts.visible_raster);
                    r.open(Arc::clone(&data)).ok().map(|d| (r, d))
                })
                .flatten();
            loop {
                let job = queue.next();
                let (r, d) = match &fast {
                    Some((r, d)) if job.req.priority == Priority::Visible => (r, d),
                    _ => (&renderer, &doc),
                };
                let t = Instant::now();
                let result = r.render_tile(d, &job.req, &CancelToken::new());
                let ms = t.elapsed().as_secs_f64() * 1000.0;
                queue.finished(job.key);
                outbox.send(match result {
                    Ok(Some(tile)) => Msg::Tile(job.key, tile, ms),
                    _ => Msg::Failed(job.key),
                });
            }
        });
    }
}

/// All render calls of the first page, top row first.
fn first_page_jobs(size: Size, scale: f32, dpr: u32, edge: u32) -> Vec<Job> {
    let grid = TileGrid::with_edge(size, scale, edge);
    let mut jobs = Vec::new();
    for row in 0..grid.rows {
        for col in 0..grid.cols {
            jobs.push(Job {
                key: Key {
                    zoom: START_ZOOM,
                    dpr,
                    page: 0,
                    col,
                    row,
                },
                req: TileRequest {
                    page: 0,
                    scale,
                    edge,
                    col,
                    row,
                    priority: Priority::Visible,
                },
            });
        }
    }
    jobs
}

impl State {
    fn drain(&mut self) {
        while let Ok(msg) = self.inbox.try_recv() {
            match msg {
                Msg::Sizes(sizes, ms) => {
                    self.times.document = Some(ms);
                    self.load(sizes);
                }
                Msg::Tile(key, tile, ms) => self.deliver(key, &tile, ms),
                Msg::Failed(key) => self.queue.done(key),
            }
        }
    }

    fn scale(&self) -> f32 {
        ZOOMS[self.zoom] * self.dpr
    }

    fn load(&mut self, sizes: Vec<Size>) {
        self.sizes = sizes;
        if let Some(ui) = self.ui.upgrade() {
            self.relayout(&ui);
        }
        self.update_wanted();
    }

    fn relayout(&mut self, ui: &MainWindow) {
        let scale = self.scale();
        let dims: Vec<(f32, f32)> = self
            .sizes
            .iter()
            .map(|&size| {
                let g = TileGrid::new(size, scale);
                (g.width_px as f32, g.height_px as f32)
            })
            .collect();
        let max_w = dims.iter().map(|d| d.0).fold(0.0, f32::max);
        self.doc_w = max_w + 2.0 * MARGIN;
        let mut y = MARGIN;
        self.layout = dims
            .iter()
            .map(|&(w, h)| {
                let rect = PageRect {
                    x: (self.doc_w - w) / 2.0,
                    y,
                    w,
                    h,
                };
                y += h + MARGIN;
                rect
            })
            .collect();
        self.doc_h = y;
        ui.set_doc_width(self.doc_w);
        ui.set_doc_height(self.doc_h);
        ui.set_pages(ModelRc::new(VecModel::from(self.layout.clone())));

        // Tiles of the previous zoom stay visible, scaled, until sharp ones replace them.
        for (i, row) in self.rows.iter().enumerate() {
            if let Some(item) = self.model.row_data(i) {
                self.model.set_row_data(i, self.item(row, item.img));
            }
        }
        for (i, &page) in self.coarse_pages.iter().enumerate() {
            if let Some(item) = self.coarse_model.row_data(i) {
                let r = &self.layout[page as usize];
                self.coarse_model.set_row_data(
                    i,
                    TileItem {
                        img: item.img,
                        x: r.x,
                        y: r.y,
                        w: r.w,
                        h: r.h,
                    },
                );
            }
        }
    }

    fn item(&self, row: &Row, img: Image) -> TileItem {
        let f = ZOOMS[self.zoom] / ZOOMS[row.key.zoom];
        let page = &self.layout[row.key.page as usize];
        TileItem {
            img,
            x: page.x + row.px * f,
            y: page.y + row.py * f,
            w: row.w * f,
            h: row.h * f,
        }
    }

    fn set_zoom(&mut self, ui: &MainWindow, zoom: usize, label: &str) {
        if zoom == self.zoom {
            return;
        }
        let t0 = Instant::now();
        let (vx, vy, vw, vh) = self.view;
        let f = ZOOMS[zoom] / ZOOMS[self.zoom];
        let (cx, cy) = (vx + vw / 2.0, vy + vh / 2.0);
        self.zoom = zoom;
        self.relayout(ui);
        let x = (cx * f - vw / 2.0).clamp(0.0, (self.doc_w - vw).max(0.0));
        let y = (cy * f - vh / 2.0).clamp(0.0, (self.doc_h - vh).max(0.0));
        ui.set_view_x(-x / self.dpr);
        ui.set_view_y(-y / self.dpr);
        self.view = (x, y, vw, vh);
        if let Some(mut ev) = self.zoom_event.take() {
            ev.superseded = true;
            self.zoom_events.push(ev);
        }
        let busy = self.queue.retarget(zoom);
        self.zoom_event = Some(ZoomEvent {
            label: format!(
                "{label} {:.0}→{:.0} %",
                ZOOMS[zoom] / f * 100.0,
                ZOOMS[zoom] * 100.0
            ),
            start: Instant::now(),
            busy,
            first_frame: None,
            center: None,
            no_white: None,
            sharp: None,
            wait: None,
            white_frames: 0,
            frames: 0,
            max_white: 0.0,
            superseded: false,
            ui_ms: 0.0,
        });
        self.update_wanted();
        if let Some(ev) = self.zoom_event.as_mut() {
            ev.ui_ms = t0.elapsed().as_secs_f64() * 1000.0;
        }
    }

    fn update_wanted(&mut self) {
        let (vx, vy, vw, vh) = self.view;
        // Before the first layout the viewport is empty; replacing the queue then would drop the eager first page.
        if vw <= 0.0 || vh <= 0.0 {
            return;
        }
        let (cx, cy) = (vx + vw / 2.0, vy + vh / 2.0);
        let (top, bottom) = match self.direction {
            1 => (vy - 0.5 * vh, vy + vh + self.ahead(vh)),
            -1 => (vy - self.ahead(vh), vy + vh + 0.5 * vh),
            _ => (vy - vh, vy + 2.0 * vh),
        };
        let (scale, edge, dpr) = (self.scale(), self.opts.render_edge, dpr_key(self.dpr));
        let mut jobs = Vec::new();
        self.visible.clear();
        for (page, rect) in self.layout.iter().enumerate() {
            if rect.y + rect.h < top || rect.y > bottom {
                continue;
            }
            let page_visible = rect.y < vy + vh && rect.y + rect.h > vy;
            if self.opts.coarse > 0.0 && !self.coarse_pages.contains(&(page as u32)) {
                let scale = self.opts.coarse * self.dpr;
                let grid = TileGrid::whole_page(self.sizes[page], scale);
                let req = TileRequest {
                    page: page as u32,
                    scale,
                    edge: grid.edge,
                    col: 0,
                    row: 0,
                    priority: if page_visible {
                        Priority::Visible
                    } else {
                        Priority::Neighbor
                    },
                };
                let key = Key {
                    zoom: COARSE,
                    dpr,
                    page: page as u32,
                    col: 0,
                    row: 0,
                };
                // A coarse image of a visible page is the cheapest way to avoid white areas.
                let dist = (rect.y + rect.h / 2.0 - cy).abs();
                jobs.push((if page_visible { -1 } else { 1 }, dist, Job { key, req }));
            }
            let grid = TileGrid::with_edge(self.sizes[page], scale, edge);
            for row in 0..grid.rows {
                for col in 0..grid.cols {
                    let (w, h) = grid.tile_size(col, row);
                    let (x, y) = (rect.x + (col * edge) as f32, rect.y + (row * edge) as f32);
                    let (w, h) = (w as f32, h as f32);
                    if y + h < top || y > bottom {
                        continue;
                    }
                    let key = Key {
                        zoom: self.zoom,
                        dpr,
                        page: page as u32,
                        col,
                        row,
                    };
                    let visible = x < vx + vw && x + w > vx && y < vy + vh && y + h > vy;
                    if visible {
                        self.visible.push(key);
                    }
                    if self.cache.contains_key(&key) {
                        continue;
                    }
                    let center = (x + w / 2.0 - cx).hypot(y + h / 2.0 - cy);
                    // Ahead tiles in scroll direction come first, nearest to the leading edge first.
                    let (class, dist) = match (visible, self.direction) {
                        (true, _) if self.opts.order == Order::Scan => (0, y * 1e5 + x),
                        (true, _) => (0, center),
                        (false, 1) if y >= vy + vh => (1, y - (vy + vh)),
                        (false, -1) if y + h <= vy => (1, vy - (y + h)),
                        (false, 0) => (1, center),
                        _ => (2, center),
                    };
                    let req = TileRequest {
                        page: page as u32,
                        scale,
                        edge,
                        col,
                        row,
                        priority: if visible {
                            Priority::Visible
                        } else {
                            Priority::Neighbor
                        },
                    };
                    jobs.push((class, dist, Job { key, req }));
                }
            }
        }
        jobs.sort_by(|a, b| a.0.cmp(&b.0).then(a.1.total_cmp(&b.1)));
        self.queue.replace(jobs.into_iter().map(|j| j.2).collect());
    }

    fn ahead(&self, vh: f32) -> f32 {
        (vh + self.velocity.abs() * self.opts.lookahead).min(4.0 * vh)
    }

    /// Updates the smoothed velocity; returns `true` when the direction class changed.
    fn track_motion(&mut self, now: Instant) -> bool {
        let y = self.view.1;
        if let Some((t0, y0)) = self.last_motion {
            let dt = now.duration_since(t0).as_secs_f32();
            if dt > 0.0 {
                let alpha = 1.0 - (-dt / VELOCITY_TAU).exp();
                self.velocity += alpha * ((y - y0) / dt - self.velocity);
            }
        }
        self.last_motion = Some((now, y));
        let direction = match self.opts.prefetch {
            Prefetch::Fixed => 0,
            Prefetch::Motion if self.velocity > MOVING => 1,
            Prefetch::Motion if self.velocity < -MOVING => -1,
            Prefetch::Motion => 0,
        };
        let changed = direction != self.direction;
        self.direction = direction;
        changed
    }

    fn covered(&self) -> bool {
        !self.visible.is_empty() && self.visible.iter().all(|k| self.cache.contains_key(k))
    }

    /// Samples the viewport: which points on pages show a sharp tile, a scaled or coarse one, or nothing.
    fn coverage(&self) -> Coverage {
        let (vx, vy, vw, vh) = self.view;
        let mut c = Coverage::default();
        if self.layout.is_empty() || vw <= 0.0 {
            return c;
        }
        let edge = self.opts.render_edge as f32;
        let dpr = dpr_key(self.dpr);
        let mut zooms: Vec<usize> = self
            .cache
            .keys()
            .filter(|k| k.zoom != self.zoom)
            .map(|k| k.zoom)
            .collect();
        zooms.sort_unstable();
        zooms.dedup();
        // 2 = sharp, 1 = scaled or coarse, 0 = white, None = off the pages.
        let classify = |x: f32, y: f32| -> Option<u8> {
            let i = self.layout.partition_point(|r| r.y + r.h <= y);
            let r = self.layout.get(i)?;
            if y < r.y || x < r.x || x >= r.x + r.w {
                return None;
            }
            let (lx, ly) = (x - r.x, y - r.y);
            let key = |zoom: usize, f: f32| Key {
                zoom,
                dpr,
                page: i as u32,
                col: (lx * f / edge) as u32,
                row: (ly * f / edge) as u32,
            };
            if self.cache.contains_key(&key(self.zoom, 1.0)) {
                Some(2)
            } else if self.coarse_pages.contains(&(i as u32))
                || zooms.iter().any(|&z| {
                    self.cache
                        .contains_key(&key(z, ZOOMS[z] / ZOOMS[self.zoom]))
                })
            {
                Some(1)
            } else {
                Some(0)
            }
        };
        let (nx, ny) = SAMPLES;
        for j in 0..ny {
            for i in 0..nx {
                let x = vx + (i as f32 + 0.5) * vw / nx as f32;
                let y = vy + (j as f32 + 0.5) * vh / ny as f32;
                match classify(x, y) {
                    Some(2) => {
                        c.on_page += 1;
                        c.sharp += 1;
                    }
                    Some(1) => c.on_page += 1,
                    Some(_) => {
                        c.on_page += 1;
                        c.white += 1;
                    }
                    None => {}
                }
            }
        }
        c.center_sharp = classify(vx + vw / 2.0, vy + vh / 2.0).is_none_or(|v| v == 2);
        c
    }

    fn deliver(&mut self, key: Key, tile: &Tile, ms: f64) {
        self.queue.done(key);
        self.render_ms.push(ms);
        if key.dpr != dpr_key(self.dpr) {
            return;
        }
        if key.zoom == COARSE {
            self.add_coarse(key.page, tile);
            return;
        }
        if key.zoom != self.zoom || self.cache.contains_key(&key) {
            return;
        }
        let g = self.opts.gpu_edge;
        let (ox, oy) = (key.col * tile.edge, key.row * tile.edge);
        for sy in (0..tile.height).step_by(g as usize) {
            for sx in (0..tile.width).step_by(g as usize) {
                let (w, h) = (g.min(tile.width - sx), g.min(tile.height - sy));
                let mut pixels = Vec::with_capacity((w * h * 4) as usize);
                for y in sy..sy + h {
                    let start = ((y * tile.width + sx) * 4) as usize;
                    pixels.extend_from_slice(&tile.rgba[start..start + (w * 4) as usize]);
                }
                let img = Image::from_rgba8(SharedPixelBuffer::<Rgba8Pixel>::clone_from_slice(
                    &pixels, w, h,
                ));
                let row = Row {
                    key,
                    px: (ox + sx) as f32,
                    py: (oy + sy) as f32,
                    w: w as f32,
                    h: h as f32,
                };
                self.model.push(self.item(&row, img));
                self.rows.push(row);
            }
        }
        self.cache.insert(key, tile.rgba.len());
        self.bytes += tile.rgba.len();
        self.peak_bytes = self.peak_bytes.max(self.bytes + self.coarse_bytes);
        self.peak_rows = self.peak_rows.max(self.rows.len());
        self.evict();
        if self.covered() {
            let stale: Vec<Key> = self
                .cache
                .keys()
                .filter(|k| k.zoom != self.zoom)
                .copied()
                .collect();
            for k in stale {
                self.remove(k);
            }
        }
    }

    fn add_coarse(&mut self, page: u32, tile: &Tile) {
        if self.coarse_pages.contains(&page) {
            return;
        }
        let img = Image::from_rgba8(SharedPixelBuffer::<Rgba8Pixel>::clone_from_slice(
            &tile.rgba,
            tile.width,
            tile.height,
        ));
        let r = &self.layout[page as usize];
        self.coarse_model.push(TileItem {
            img,
            x: r.x,
            y: r.y,
            w: r.w,
            h: r.h,
        });
        self.coarse_pages.push(page);
        self.coarse_bytes += tile.rgba.len();
        self.peak_bytes = self.peak_bytes.max(self.bytes + self.coarse_bytes);
    }

    fn evict(&mut self) {
        let center = self.view.1 + self.view.3 / 2.0;
        let edge = self.opts.render_edge as f32;
        while self.bytes > self.opts.budget {
            // Old-zoom tiles go first, then current ones farthest from the viewport.
            let score = |k: &Key| {
                if k.zoom != self.zoom {
                    f32::MAX
                } else {
                    let y = self.layout[k.page as usize].y + (k.row as f32 + 0.5) * edge;
                    (y - center).abs()
                }
            };
            let victim = self
                .cache
                .keys()
                .filter(|k| !self.visible.contains(k))
                .max_by(|a, b| score(a).total_cmp(&score(b)))
                .copied();
            let Some(key) = victim else { break };
            self.remove(key);
        }
    }

    fn remove(&mut self, key: Key) {
        if let Some(bytes) = self.cache.remove(&key) {
            self.bytes -= bytes;
        }
        for i in (0..self.rows.len()).rev() {
            if self.rows[i].key == key {
                self.rows.remove(i);
                self.model.remove(i);
            }
        }
    }

    fn on_frame(&mut self, now: Instant) {
        let ms = spike::since_start_ms();
        if self.times.first_frame.is_none() {
            self.times.first_frame = Some(ms);
            println!("first frame after {ms:.0} ms");
        }
        // The first frame is drawn before any timer ran, so the viewport is only known here.
        if self.times.first_frame == Some(ms)
            && let Some(ui) = self.ui.upgrade()
            && self.sync_view(&ui)
        {
            self.update_wanted();
        }
        let cov = self.coverage();
        if self.times.first_content.is_none() && cov.on_page > cov.white {
            self.times.first_content = Some(ms);
        }
        let covered = self.covered();
        if covered && self.times.first_sharp.is_none() {
            self.times.first_sharp = Some(ms);
            println!("first sharp view after {ms:.0} ms");
            if self.opts.startup {
                self.quit = true;
            }
        }
        if let Some(ev) = self.zoom_event.as_mut() {
            let t = now.duration_since(ev.start).as_secs_f64() * 1000.0;
            ev.frames += 1;
            ev.first_frame.get_or_insert(t);
            if cov.center_sharp {
                ev.center.get_or_insert(t);
            }
            if cov.white == 0 {
                ev.no_white.get_or_insert(t);
            } else {
                ev.white_frames += 1;
                ev.max_white = ev
                    .max_white
                    .max(cov.white as f32 / cov.on_page.max(1) as f32);
            }
            if covered {
                ev.sharp = Some(t);
                ev.wait = self
                    .queue
                    .target_started()
                    .map(|s| s.saturating_duration_since(ev.start).as_secs_f64() * 1000.0);
                if let Some(ev) = self.zoom_event.take() {
                    self.zoom_events.push(ev);
                }
            }
        }
        if let Some(phase) = self.phases.last_mut() {
            phase.stats.record(now);
            phase.frames += 1;
            phase.settled |= covered;
            if !phase.settled {
                phase.startup += 1;
            } else if !covered {
                phase.incomplete += 1;
            }
        }
    }

    fn begin(&mut self, name: &'static str) {
        self.phases.push(Phase {
            name,
            ..Phase::default()
        });
    }

    fn tick(&mut self, now: Instant, ui: &MainWindow) {
        if self.quit {
            self.quit = false;
            self.report_start();
            let _ = slint::quit_event_loop();
            return;
        }
        // The scale factor is only final once the native window exists.
        if ui.window().has_winit_window() {
            let dpr = ui.window().scale_factor();
            if (dpr - dpr_hint()).abs() > 0.001 {
                let _ = std::fs::write(dpr_hint_path(), dpr.to_string());
            }
            if (dpr - self.dpr).abs() > 0.001 {
                self.dpr = dpr;
                let keys: Vec<Key> = self.cache.keys().copied().collect();
                for key in keys {
                    self.remove(key);
                }
                self.coarse_pages.clear();
                self.coarse_model.clear();
                self.coarse_bytes = 0;
                self.relayout(ui);
                self.view = (0.0, 0.0, 0.0, 0.0);
            }
        }
        let moved = self.sync_view(ui);
        if self.track_motion(now) || moved {
            self.update_wanted();
        }
        self.drive_bench(now, ui);
        // Redrawing every refresh makes dropped frames measurable while tiles arrive.
        if self.phases.last().is_some() && !matches!(self.step, Some(Step::Finished)) {
            ui.window().request_redraw();
        }

        let status = format!(
            "Zoom {:.0} % · {} GPU-Kacheln · Cache {} MB · {} Aufträge offen",
            ZOOMS[self.zoom] * 100.0,
            self.rows.len(),
            (self.bytes + self.coarse_bytes) >> 20,
            self.queue.outstanding()
        );
        if status != self.status {
            ui.set_status(status.as_str().into());
            self.status = status;
        }
    }

    /// Reads the viewport from the UI; returns `true` if it changed.
    fn sync_view(&mut self, ui: &MainWindow) -> bool {
        let d = self.dpr;
        let view = (
            -ui.get_view_x() * d,
            -ui.get_view_y() * d,
            ui.get_view_width() * d,
            ui.get_view_height() * d,
        );
        let moved = view != self.view;
        self.view = view;
        moved
    }

    fn scroll_to(&mut self, ui: &MainWindow, now: Instant, y: f32) {
        let y = y.clamp(0.0, (self.doc_h - self.view.3).max(0.0));
        ui.set_view_y(-y / self.dpr);
        self.view.1 = y;
        self.track_motion(now);
        self.update_wanted();
    }

    fn drive_bench(&mut self, now: Instant, ui: &MainWindow) {
        let Some(step) = self.step.take() else { return };
        let speed = self.opts.speed;
        self.step = Some(match step {
            Step::Warmup if self.times.first_sharp.is_some() => {
                self.snap(ui, "1-first-sharp");
                self.begin("scroll at 150 %");
                Step::ScrollCold {
                    start: now,
                    y0: self.view.1,
                }
            }
            Step::ScrollCold { start, y0 } => {
                let t = now.duration_since(start).as_secs_f32();
                if t < 5.0 {
                    self.scroll_to(ui, now, y0 + speed * t);
                    if t >= 2.5 {
                        self.snap(ui, "2-scrolling");
                    }
                    Step::ScrollCold { start, y0 }
                } else {
                    self.begin("zoom 150→293→150 %");
                    Step::Zoom {
                        start: now,
                        applied: 0,
                    }
                }
            }
            Step::Zoom { start, applied } => {
                let t = now.duration_since(start).as_secs_f32();
                if applied < 6 && t >= applied as f32 {
                    let (target, label) = if applied < 3 {
                        (self.zoom + 1, "in")
                    } else {
                        (self.zoom - 1, "out")
                    };
                    self.set_zoom(ui, target, label);
                    if applied == 0 {
                        self.snap(ui, "3-zoom-scaled");
                    }
                    Step::Zoom {
                        start,
                        applied: applied + 1,
                    }
                } else if t >= 6.5 {
                    self.set_zoom(ui, 6, "jump");
                    self.begin("scroll at 293 %");
                    Step::ScrollZoomed {
                        start: now,
                        y0: self.view.1,
                    }
                } else {
                    if applied == 1 && t >= 0.9 {
                        self.snap(ui, "4-zoom-sharp");
                    }
                    Step::Zoom { start, applied }
                }
            }
            Step::ScrollZoomed { start, y0 } => {
                let t = now.duration_since(start).as_secs_f32();
                if t < 4.0 {
                    self.scroll_to(ui, now, y0 + speed * t);
                    Step::ScrollZoomed { start, y0 }
                } else {
                    self.snap(ui, "5-scroll-zoomed");
                    self.set_zoom(ui, START_ZOOM, "after scroll");
                    self.begin("fast scroll at 150 %");
                    Step::ScrollFast {
                        start: now,
                        y0: self.view.1,
                    }
                }
            }
            Step::ScrollFast { start, y0 } => {
                let t = now.duration_since(start).as_secs_f32();
                if t < 2.5 {
                    self.scroll_to(ui, now, y0 + 2.0 * speed * t);
                    Step::ScrollFast { start, y0 }
                } else {
                    self.begin("rapid zoom");
                    Step::RapidZoom {
                        start: now,
                        applied: 0,
                    }
                }
            }
            // Three steps in and out 120 ms apart, like a wheel or pinch gesture, 1.5 s rest between.
            Step::RapidZoom { start, applied } => {
                let t = now.duration_since(start).as_secs_f32();
                let at = |i: usize| (i / 3) as f32 * 1.5 + (i % 3) as f32 * 0.12;
                if applied < 6 && t >= at(applied) {
                    let (target, label) = if applied < 3 {
                        (self.zoom + 1, "rapid in")
                    } else {
                        (self.zoom - 1, "rapid out")
                    };
                    self.set_zoom(ui, target, label);
                    Step::RapidZoom {
                        start,
                        applied: applied + 1,
                    }
                } else if t >= 3.0 {
                    self.report();
                    let _ = slint::quit_event_loop();
                    Step::Finished
                } else {
                    Step::RapidZoom { start, applied }
                }
            }
            other => other,
        });
    }

    fn snap(&mut self, ui: &MainWindow, name: &'static str) {
        let Some(dir) = self.opts.snapshot.clone() else {
            return;
        };
        if !self.snapped.insert(name) {
            return;
        }
        let result = ui
            .window()
            .take_snapshot()
            .map_err(|e| e.to_string())
            .and_then(|shot| write_png(&dir.join(format!("{name}.png")), &shot));
        if let Err(e) = result {
            eprintln!("snapshot {name}: {e}");
        }
    }

    fn report_start(&self) {
        let t = &self.times;
        let f = |v: Option<f64>| v.map_or("-".into(), |v| format!("{v:.0}"));
        let (ws, private) = memory_stats::memory_stats()
            .map_or((0, 0), |m| (m.physical_mem >> 20, m.virtual_mem >> 20));
        println!(
            "START component {} | document {} | surface {} | first frame {} | window {} | first content {} | first sharp {} | working set {} MB | private {} MB",
            f(t.component),
            f(t.document),
            f(t.surface),
            f(t.first_frame),
            f(t.window),
            f(t.first_content),
            f(t.first_sharp),
            ws,
            private
        );
    }

    fn report(&self) {
        let hz = self.opts.hz;
        self.report_start();
        println!(
            "display scale {:.2}, prefetch {:?}, {} workers x {} raster threads ({} for visible), coarse {}, order {:?}",
            self.dpr,
            self.opts.prefetch,
            self.opts.workers,
            self.opts.raster_threads,
            self.opts.visible_raster,
            self.opts.coarse,
            self.opts.order
        );
        for p in &self.phases {
            println!(
                "PHASE {}: {} | startup {} frames | incomplete {} of {} frames ({:.1} %)",
                p.name,
                p.stats.report(hz),
                p.startup,
                p.incomplete,
                p.frames,
                p.incomplete as f64 * 100.0 / p.frames.max(1) as f64
            );
        }
        let f = |v: Option<f64>| v.map_or("-".into(), |v| format!("{v:.0}"));
        for e in &self.zoom_events {
            println!(
                "ZOOM {:<22} | busy {} | wait {:>3} | frame {:>3} | center {:>4} | no white {:>4} | sharp {:>4} | white frames {:>3} of {:>3}, max {:.0} % | ui {:.1} ms{}",
                e.label,
                e.busy,
                f(e.wait),
                f(e.first_frame),
                f(e.center),
                f(e.no_white),
                f(e.sharp),
                e.white_frames,
                e.frames,
                e.max_white * 100.0,
                e.ui_ms,
                if e.superseded { " | superseded" } else { "" }
            );
        }
        let mut r = self.render_ms.clone();
        r.sort_by(f64::total_cmp);
        if !r.is_empty() {
            println!(
                "render calls {} | avg {:.1} ms | p95 {:.1} ms | max {:.1} ms",
                r.len(),
                r.iter().sum::<f64>() / r.len() as f64,
                r[((r.len() - 1) as f64 * 0.95) as usize],
                r[r.len() - 1]
            );
        }
        println!(
            "cache peak {} MB of {} MB budget | GPU tiles peak {}",
            self.peak_bytes >> 20,
            self.opts.budget >> 20,
            self.peak_rows
        );
    }
}

fn write_png(path: &Path, shot: &SharedPixelBuffer<Rgba8Pixel>) -> Result<(), String> {
    std::fs::create_dir_all(path.parent().unwrap_or(Path::new("."))).map_err(|e| e.to_string())?;
    let file = std::fs::File::create(path).map_err(|e| e.to_string())?;
    let mut encoder = png::Encoder::new(std::io::BufWriter::new(file), shot.width(), shot.height());
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    encoder
        .write_header()
        .and_then(|mut w| w.write_image_data(shot.as_bytes()))
        .map_err(|e| e.to_string())
}

fn fail(msg: &str) -> ! {
    eprintln!("{msg}");
    std::process::exit(2)
}
