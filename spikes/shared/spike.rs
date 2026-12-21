//! Shared parts of the GUI spikes, included by both apps via `#[path]`.
//!
//! Keeping page rendering and measurement identical in both apps means the
//! numbers differ only by the GUI toolkit. Pages are rendered by hayro on a
//! background thread at a fixed scale and handed to the UI as RGBA images.
//!
//! ```text
//! gui-<toolkit> [--bench SECONDS] [--speed PX_PER_S] [--hz REFRESH] [--pages N] [--scale S] [FILE]
//! ```

#![allow(dead_code)]

use std::path::{Path, PathBuf};
use std::sync::{Arc, OnceLock};
use std::time::Instant;

use blatt_render::{CancelToken, Priority, Renderer, TileGrid, TileRequest};
use blatt_render_hayro::HayroRenderer;

static START: OnceLock<Instant> = OnceLock::new();

/// Records process start; call first thing in `main`.
pub fn mark_start() {
    START.get_or_init(Instant::now);
}

/// Returns milliseconds since [`mark_start`].
pub fn since_start_ms() -> f64 {
    START
        .get()
        .map_or(0.0, |s| s.elapsed().as_secs_f64() * 1000.0)
}

#[derive(Debug, Clone)]
pub struct Args {
    pub file: PathBuf,
    pub scale: f32,
    pub pages: u32,
    pub refresh_hz: f64,
    pub bench: Option<Bench>,
}

/// Automatic scrolling at constant speed, started once all pages are rendered.
#[derive(Debug, Clone, Copy)]
pub struct Bench {
    pub seconds: f64,
    pub speed: f64,
}

impl Args {
    pub fn parse() -> Result<Self, String> {
        let mut args = Self {
            file: Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("../../target/spike/synthetic/text-100.pdf"),
            scale: 1.5,
            // Enough pages for the scroll distance, few enough to keep all of them in memory.
            pages: 30,
            refresh_hz: 120.0,
            bench: None,
        };
        let mut it = std::env::args().skip(1);
        while let Some(arg) = it.next() {
            let mut value = || it.next().ok_or_else(|| format!("{arg} needs a value"));
            let num = |v: String| v.parse::<f64>().map_err(|e| format!("{arg}: {e}"));
            match arg.as_str() {
                "--bench" => {
                    let seconds = num(value()?)?;
                    args.bench = Some(Bench {
                        seconds,
                        speed: args.bench.map_or(3000.0, |b| b.speed),
                    });
                }
                "--speed" => {
                    let speed = num(value()?)?;
                    args.bench = Some(Bench {
                        seconds: args.bench.map_or(8.0, |b| b.seconds),
                        speed,
                    });
                }
                "--hz" => args.refresh_hz = num(value()?)?,
                "--pages" => args.pages = num(value()?)? as u32,
                "--scale" => args.scale = num(value()?)? as f32,
                _ => args.file = PathBuf::from(arg),
            }
        }
        Ok(args)
    }
}

pub struct PageImage {
    pub index: u32,
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

/// Pixel sizes of the pages that will be rendered, known before any pixels exist.
pub struct Layout {
    pub sizes: Vec<(u32, u32)>,
}

/// Opens the file and renders its first pages in order on a background thread.
///
/// `sink` is called on that thread once per finished page.
pub fn start_rendering(
    args: &Args,
    sink: impl Fn(PageImage) + Send + 'static,
) -> Result<Layout, String> {
    let data: Arc<[u8]> = std::fs::read(&args.file)
        .map_err(|e| format!("{}: {e}", args.file.display()))?
        .into();
    let renderer = HayroRenderer::new();
    let doc = renderer.open(data).map_err(|e| e.to_string())?;
    let count = renderer.page_count(&doc).min(args.pages);
    let mut grids = Vec::new();
    for page in 0..count {
        let size = renderer.page_size(&doc, page).map_err(|e| e.to_string())?;
        grids.push(TileGrid::whole_page(size, args.scale));
    }
    let sizes = grids.iter().map(|g| (g.width_px, g.height_px)).collect();

    let scale = args.scale;
    std::thread::spawn(move || {
        for (page, grid) in (0..).zip(grids) {
            let req = TileRequest {
                page,
                scale,
                edge: grid.edge,
                col: 0,
                row: 0,
                priority: Priority::Visible,
            };
            match renderer.render_tile(&doc, &req, &CancelToken::new()) {
                Ok(Some(tile)) => sink(PageImage {
                    index: page,
                    width: tile.width,
                    height: tile.height,
                    rgba: tile.rgba,
                }),
                Ok(None) => {}
                Err(e) => eprintln!("page {page}: {e}"),
            }
        }
    });
    Ok(Layout { sizes })
}

#[derive(Default)]
pub struct FrameStats {
    last: Option<Instant>,
    intervals_ms: Vec<f64>,
}

impl FrameStats {
    pub fn record(&mut self, now: Instant) {
        if let Some(last) = self.last {
            self.intervals_ms
                .push(now.duration_since(last).as_secs_f64() * 1000.0);
        }
        self.last = Some(now);
    }

    pub fn report(&self, refresh_hz: f64) -> String {
        let mut v = self.intervals_ms.clone();
        if v.is_empty() {
            return "no frames recorded".into();
        }
        v.sort_by(f64::total_cmp);
        let pct = |p: f64| v[((v.len() - 1) as f64 * p).round() as usize];
        let budget = 1000.0 / refresh_hz;
        // A frame that took more than 1.5 budgets means at least one refresh showed the old image.
        let missed = v.iter().filter(|&&ms| ms > budget * 1.5).count();
        let total: f64 = v.iter().sum();
        format!(
            "frames {} | avg {:.1} fps | p50 {:.2} ms | p95 {:.2} ms | p99 {:.2} ms | max {:.2} ms | missed {} ({:.1} %) at {refresh_hz} Hz",
            v.len(),
            v.len() as f64 * 1000.0 / total,
            pct(0.50),
            pct(0.95),
            pct(0.99),
            v[v.len() - 1],
            missed,
            missed as f64 * 100.0 / v.len() as f64,
        )
    }
}

pub enum Tick {
    Waiting,
    Scroll(f32),
    Done(String),
}

/// Drives the automatic scroll and collects frame times while it runs.
pub struct BenchRun {
    bench: Bench,
    refresh_hz: f64,
    started: Option<Instant>,
    pub stats: FrameStats,
}

impl BenchRun {
    pub fn new(bench: Bench, refresh_hz: f64) -> Self {
        Self {
            bench,
            refresh_hz,
            started: None,
            stats: FrameStats::default(),
        }
    }

    pub fn is_running(&self) -> bool {
        self.started.is_some()
    }

    /// Advances the benchmark; `ready` tells whether all pages are rendered.
    pub fn tick(&mut self, now: Instant, ready: bool) -> Tick {
        let Some(started) = self.started else {
            if !ready {
                return Tick::Waiting;
            }
            println!(
                "all pages rendered after {:.0} ms, scrolling",
                since_start_ms()
            );
            self.started = Some(now);
            return Tick::Scroll(0.0);
        };
        let t = now.duration_since(started).as_secs_f64();
        if t >= self.bench.seconds {
            return Tick::Done(self.stats.report(self.refresh_hz));
        }
        Tick::Scroll((t * self.bench.speed) as f32)
    }
}
