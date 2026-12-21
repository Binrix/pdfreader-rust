//! GUI spike, part 2: Slint with tiled rendering while scrolling and zooming.
//!
//! hayro renders pages in large calls (1024 px) on worker threads; the UI
//! shows them as smaller GPU tiles (256 px). Only tiles near the viewport are
//! requested, and a memory budget evicts the rest. Zooming first scales the
//! existing tiles and then replaces them with sharp ones.
//!
//! ```text
//! tiles [--bench] [--workers N] [--raster-threads N] [--render-edge PX]
//!       [--gpu-edge PX] [--budget-mb MB] [--prefetch fixed|motion] [--lookahead-s S]
//!       [--speed PX_PER_S] [--hz HZ] [--snapshot DIR] [FILE]
//! ```

#[path = "../../../shared/spike.rs"]
mod spike;

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

use blatt_render::{CancelToken, Priority, Renderer, Size, Tile, TileGrid, TileRequest};
use blatt_render_hayro::HayroRenderer;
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
        title: "Blatt GUI-Spike 2 (Slint, Kacheln)";
        preferred-width: 1000px;
        preferred-height: 900px;

        in property <[PageRect]> pages;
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
                for t in root.tiles: Image { x: t.x * 1phx; y: t.y * 1phx; width: t.w * 1phx; height: t.h * 1phx; source: t.img; }
            }
        }
    }
}

/// Scales in pixels per PDF point; 1.5 is the starting zoom.
const ZOOMS: [f32; 8] = [0.75, 1.0, 1.25, 1.5, 1.875, 2.344, 2.93, 3.66];
const START_ZOOM: usize = 3;
const MARGIN: f32 = 16.0;
/// Below this speed (physical px/s) the view counts as resting and prefetches evenly.
const MOVING: f32 = 200.0;
/// Time constant of the velocity smoothing, in seconds.
const VELOCITY_TAU: f32 = 0.1;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Prefetch {
    /// One viewport above and below, ordered by distance to the center.
    Fixed,
    /// Extends ahead in scroll direction by the distance covered within the lookahead time.
    Motion,
}

struct Opts {
    file: PathBuf,
    bench: bool,
    workers: usize,
    raster_threads: u16,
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
}

impl Opts {
    fn parse() -> Result<Self, String> {
        let mut o = Self {
            file: Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("../../target/spike/synthetic/text-100.pdf"),
            bench: false,
            workers: 2,
            raster_threads: 2,
            render_edge: 1024,
            gpu_edge: 256,
            budget: 256 << 20,
            // Measured: motion-aware prefetch never filled a gap the fixed one left, but cost 25 % more renders.
            prefetch: Prefetch::Fixed,
            lookahead: 0.6,
            speed: 3000.0,
            hz: 120.0,
            snapshot: None,
        };
        let mut it = std::env::args().skip(1);
        while let Some(arg) = it.next() {
            let mut value = || it.next().ok_or_else(|| format!("{arg} needs a value"));
            let num = |v: String| v.parse::<f64>().map_err(|e| format!("{arg}: {e}"));
            match arg.as_str() {
                "--bench" => o.bench = true,
                "--workers" => o.workers = num(value()?)?.max(1.0) as usize,
                "--raster-threads" => o.raster_threads = num(value()?)? as u16,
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
        Ok(o)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
struct Key {
    zoom: usize,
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

    fn next(&self) -> Job {
        let mut j = self.jobs.lock().expect("queue poisoned");
        loop {
            if !j.pending.is_empty() {
                let job = j.pending.remove(0);
                j.in_flight.insert(job.key);
                return job;
            }
            j = self.ready.wait(j).expect("queue poisoned");
        }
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
    /// Scrolling redraws every refresh; zooming redraws only on change, so fps means nothing there.
    continuous: bool,
    stats: spike::FrameStats,
    frames: usize,
    /// Frames before the view was first complete in this phase, e.g. after a zoom change.
    startup: usize,
    /// Frames with a missing visible tile after that: the prefetch fell behind.
    incomplete: usize,
    settled: bool,
}

enum Step {
    Warmup,
    ScrollCold { start: Instant, y0: f32 },
    Zoom { start: Instant, applied: usize },
    ScrollZoomed { start: Instant, y0: f32 },
    ScrollFast { start: Instant, y0: f32 },
    Finished,
}

struct State {
    opts: Opts,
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
    queue: Arc<Queue>,
    render_ms: Vec<f64>,
    first_frame: bool,
    first_sharp: bool,
    zoom_started: Option<Instant>,
    sharp_ms: Vec<f64>,
    zoom_frame: Option<Instant>,
    response_ms: Vec<f64>,
    phases: Vec<Phase>,
    step: Option<Step>,
    status: String,
    snapped: HashSet<&'static str>,
    /// Smoothed scroll speed in physical px/s, positive downwards.
    velocity: f32,
    last_motion: Option<(Instant, f32)>,
    direction: i8,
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

fn main() {
    spike::mark_start();
    let opts = Opts::parse().unwrap_or_else(|e| fail(&e));
    let data: Arc<[u8]> = std::fs::read(&opts.file)
        .unwrap_or_else(|e| fail(&format!("{}: {e}", opts.file.display())))
        .into();

    // Each render thread opens its own copy: a hayro document lives on one thread.
    let probe = HayroRenderer::new();
    let doc = probe
        .open(Arc::clone(&data))
        .unwrap_or_else(|e| fail(&e.to_string()));
    let sizes: Vec<Size> = (0..probe.page_count(&doc))
        .map(|p| {
            probe
                .page_size(&doc, p)
                .unwrap_or_else(|e| fail(&e.to_string()))
        })
        .collect();
    drop(doc);

    let ui = MainWindow::new().unwrap_or_else(|e| fail(&e.to_string()));
    println!("window created after {:.0} ms", spike::since_start_ms());

    let queue = Arc::new(Queue::default());
    for _ in 0..opts.workers {
        spawn_worker(
            Arc::clone(&data),
            opts.raster_threads,
            Arc::clone(&queue),
            ui.as_weak(),
        );
    }

    let model = Rc::new(VecModel::<TileItem>::default());
    ui.set_tiles(ModelRc::from(model.clone()));
    let bench = opts.bench;
    let state = Rc::new(RefCell::new(State {
        opts,
        dpr: ui.window().scale_factor(),
        sizes,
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
        queue,
        render_ms: Vec::new(),
        first_frame: false,
        first_sharp: false,
        zoom_started: None,
        sharp_ms: Vec::new(),
        zoom_frame: None,
        response_ms: Vec::new(),
        phases: Vec::new(),
        step: bench.then_some(Step::Warmup),
        status: String::new(),
        snapped: HashSet::new(),
        velocity: 0.0,
        last_motion: None,
        direction: 0,
    }));
    state.borrow_mut().relayout(&ui);
    STATE.with(|s| *s.borrow_mut() = Some(state));

    let weak = ui.as_weak();
    ui.on_zoom(move |delta| {
        let Some(ui) = weak.upgrade() else { return };
        with_state(|s| {
            let z = s
                .zoom
                .saturating_add_signed(delta as isize)
                .min(ZOOMS.len() - 1);
            s.set_zoom(&ui, z);
        });
    });

    let notifier = ui.window().set_rendering_notifier(move |state, _| {
        if matches!(state, slint::RenderingState::AfterRendering) {
            let now = Instant::now();
            try_with_state(|s| s.on_frame(now));
        }
    });
    if let Err(e) = notifier {
        eprintln!("frame timing unavailable with this renderer: {e:?}");
    }

    // Polls the scroll position and drives the benchmark; Slint redraws at most once per refresh.
    let timer = Timer::default();
    let weak = ui.as_weak();
    timer.start(TimerMode::Repeated, Duration::from_millis(4), move || {
        let Some(ui) = weak.upgrade() else { return };
        with_state(|s| s.tick(Instant::now(), &ui));
    });

    ui.run().unwrap_or_else(|e| fail(&e.to_string()));
}

fn spawn_worker(
    data: Arc<[u8]>,
    raster_threads: u16,
    queue: Arc<Queue>,
    weak: slint::Weak<MainWindow>,
) {
    std::thread::spawn(move || {
        let renderer = HayroRenderer::with_raster_threads(raster_threads);
        let Ok(doc) = renderer.open(data) else { return };
        loop {
            let job = queue.next();
            let t = Instant::now();
            let result = renderer.render_tile(&doc, &job.req, &CancelToken::new());
            let ms = t.elapsed().as_secs_f64() * 1000.0;
            match result {
                Ok(Some(tile)) => {
                    let _ = weak.upgrade_in_event_loop(move |_| {
                        with_state(|s| s.deliver(job.key, &tile, ms));
                    });
                }
                _ => queue.done(job.key),
            }
        }
    });
}

impl State {
    fn scale(&self) -> f32 {
        ZOOMS[self.zoom] * self.dpr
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

    fn set_zoom(&mut self, ui: &MainWindow, zoom: usize) {
        if zoom == self.zoom {
            return;
        }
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
        self.zoom_started = Some(Instant::now());
        self.zoom_frame = self.zoom_started;
        self.update_wanted();
    }

    fn update_wanted(&mut self) {
        let (vx, vy, vw, vh) = self.view;
        let (cx, cy) = (vx + vw / 2.0, vy + vh / 2.0);
        let (top, bottom) = match self.direction {
            1 => (vy - 0.5 * vh, vy + vh + self.ahead(vh)),
            -1 => (vy - self.ahead(vh), vy + vh + 0.5 * vh),
            _ => (vy - vh, vy + 2.0 * vh),
        };
        let (scale, edge) = (self.scale(), self.opts.render_edge);
        let mut jobs = Vec::new();
        self.visible.clear();
        for (page, rect) in self.layout.iter().enumerate() {
            if rect.y + rect.h < top || rect.y > bottom {
                continue;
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
                    // Ahead tiles in scroll direction come first, nearest to the leading edge first.
                    let (class, dist) = match (visible, self.direction) {
                        (true, _) => (0, (x + w / 2.0 - cx).hypot(y + h / 2.0 - cy)),
                        (false, 1) if y >= vy + vh => (1, y - (vy + vh)),
                        (false, -1) if y + h <= vy => (1, vy - (y + h)),
                        (false, 0) => (1, (x + w / 2.0 - cx).hypot(y + h / 2.0 - cy)),
                        _ => (2, (x + w / 2.0 - cx).hypot(y + h / 2.0 - cy)),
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

    fn deliver(&mut self, key: Key, tile: &Tile, ms: f64) {
        self.queue.done(key);
        self.render_ms.push(ms);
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
        self.peak_bytes = self.peak_bytes.max(self.bytes);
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
        if !self.first_frame {
            self.first_frame = true;
            println!("first frame after {:.0} ms", spike::since_start_ms());
        }
        let covered = self.covered();
        if covered && !self.first_sharp {
            self.first_sharp = true;
            println!("first sharp view after {:.0} ms", spike::since_start_ms());
        }
        if let Some(start) = self.zoom_frame.take() {
            self.response_ms
                .push(start.elapsed().as_secs_f64() * 1000.0);
        }
        if covered && let Some(start) = self.zoom_started.take() {
            self.sharp_ms.push(start.elapsed().as_secs_f64() * 1000.0);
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

    fn begin(&mut self, name: &'static str, continuous: bool) {
        self.phases.push(Phase {
            name,
            continuous,
            ..Phase::default()
        });
    }

    fn tick(&mut self, now: Instant, ui: &MainWindow) {
        // The scale factor is only final once the native window exists.
        let dpr = ui.window().scale_factor();
        if (dpr - self.dpr).abs() > 0.001 {
            self.dpr = dpr;
            let keys: Vec<Key> = self.cache.keys().copied().collect();
            for key in keys {
                self.remove(key);
            }
            self.relayout(ui);
            self.view = (0.0, 0.0, 0.0, 0.0);
        }
        let d = self.dpr;
        let view = (
            -ui.get_view_x() * d,
            -ui.get_view_y() * d,
            ui.get_view_width() * d,
            ui.get_view_height() * d,
        );
        let moved = view != self.view;
        self.view = view;
        if self.track_motion(now) || moved {
            self.update_wanted();
        }
        self.drive_bench(now, ui);

        let status = format!(
            "Zoom {:.0} % · {} GPU-Kacheln · Cache {} MB · {} Aufträge offen",
            ZOOMS[self.zoom] * 100.0,
            self.rows.len(),
            self.bytes >> 20,
            self.queue.outstanding()
        );
        if status != self.status {
            ui.set_status(status.as_str().into());
            self.status = status;
        }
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
            Step::Warmup if self.first_sharp => {
                self.snap(ui, "1-first-sharp");
                self.begin("scroll at 150 %", true);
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
                    self.begin("zoom 150→293→150 %", false);
                    Step::Zoom {
                        start: now,
                        applied: 0,
                    }
                }
            }
            Step::Zoom { start, applied } => {
                let t = now.duration_since(start).as_secs_f32();
                if applied < 6 && t >= applied as f32 {
                    let target = if applied < 3 {
                        self.zoom + 1
                    } else {
                        self.zoom - 1
                    };
                    self.set_zoom(ui, target);
                    if applied == 0 {
                        self.snap(ui, "3-zoom-scaled");
                    }
                    Step::Zoom {
                        start,
                        applied: applied + 1,
                    }
                } else if t >= 6.5 {
                    self.set_zoom(ui, 6);
                    self.begin("scroll at 293 %", true);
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
                    self.set_zoom(ui, START_ZOOM);
                    self.begin("fast scroll at 150 %", true);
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
                    self.report();
                    let _ = slint::quit_event_loop();
                    Step::Finished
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

    fn report(&self) {
        let hz = self.opts.hz;
        println!(
            "display scale {:.2}, tiles rendered at device resolution, prefetch {:?} (lookahead {} s), {} workers",
            self.dpr, self.opts.prefetch, self.opts.lookahead, self.opts.workers
        );
        for p in self.phases.iter().filter(|p| !p.continuous) {
            println!(
                "{}: {} frames, incomplete {}",
                p.name,
                p.frames,
                p.startup + p.incomplete
            );
        }
        for p in self.phases.iter().filter(|p| p.continuous) {
            println!(
                "{}: {} | startup {} frames | incomplete {} of {} frames ({:.1} %)",
                p.name,
                p.stats.report(hz),
                p.startup,
                p.incomplete,
                p.frames,
                p.incomplete as f64 * 100.0 / p.frames.max(1) as f64
            );
        }
        let mut sharp = self.sharp_ms.clone();
        sharp.sort_by(f64::total_cmp);
        let mut response = self.response_ms.clone();
        response.sort_by(f64::total_cmp);
        println!(
            "zoom to first frame: {} ms",
            response
                .iter()
                .map(|ms| format!("{ms:.0}"))
                .collect::<Vec<_>>()
                .join(", ")
        );
        println!(
            "zoom to sharp: {} ms",
            sharp
                .iter()
                .map(|ms| format!("{ms:.0}"))
                .collect::<Vec<_>>()
                .join(", ")
        );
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
