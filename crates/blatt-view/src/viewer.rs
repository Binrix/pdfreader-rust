//! The viewer state the GUI drives.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use blatt_render::{CancelToken, Priority, Size, Tile, TileRequest};

use crate::cache::{Retention, TileCache};
use crate::geom::{Point, Rect};
use crate::gpu::{self, GpuTile, RenderKey};
use crate::layout::{Layout, PageSlot};
use crate::plan::{self, Want};

/// Smallest zoom [`Viewer::set_zoom`] accepts.
pub const MIN_ZOOM: f32 = 0.05;
/// Largest zoom [`Viewer::set_zoom`] accepts.
pub const MAX_ZOOM: f32 = 32.0;
/// Smallest device scale [`Viewer::set_device_scale`] accepts.
pub const MIN_DEVICE_SCALE: f32 = 0.25;
/// Largest device scale [`Viewer::set_device_scale`] accepts.
pub const MAX_DEVICE_SCALE: f32 = 8.0;

/// Tuning of the viewer; the defaults are the values the tiles spike confirmed.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Config {
    /// Edge length of one render call in device pixels.
    pub render_edge: u32,
    /// Edge length of the tiles handed to the GPU; must divide `render_edge`.
    pub gpu_edge: u32,
    /// Space between pages and around them, in logical pixels.
    pub page_gap: f32,
    /// How far the prefetch window reaches beyond each side of the viewport,
    /// in viewport sizes.
    pub prefetch: f64,
    /// Upper bound for cached pixels in bytes; visible tiles may exceed it.
    pub budget: usize,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            // Fewer, larger render calls are faster; smaller textures upload without stutter.
            render_edge: 1024,
            gpu_edge: 256,
            page_gap: 16.0,
            // Motion-aware prefetch rendered 20-25 % more without filling a single gap.
            prefetch: 1.0,
            budget: 256 << 20,
        }
    }
}

/// A render call handed to a worker.
///
/// The same job may appear in several [`Plan`]s while it is wanted; its
/// `id` stays the same, so a queue can tell it is already running.
#[derive(Debug, Clone)]
pub struct Job {
    pub id: u64,
    pub request: TileRequest,
    /// Set by the viewer once the job is no longer wanted.
    pub cancel: CancelToken,
}

impl Job {
    /// Returns the render tile this job produces.
    pub fn key(&self) -> RenderKey {
        RenderKey::of(&self.request)
    }
}

/// What came of a [`Job`].
#[derive(Debug)]
pub enum Outcome {
    Rendered(Tile),
    /// The renderer saw the cancel token and stopped.
    Cancelled,
    /// The renderer failed; the message is for logs.
    Failed(String),
}

/// Render work after a change of the view.
#[derive(Debug, Clone, Default)]
pub struct Plan {
    /// Every job the view still needs, most urgent first.
    ///
    /// Replace the pending queue with this list; jobs already running appear
    /// again and must not be started twice.
    pub jobs: Vec<Job>,
    /// Number of jobs cancelled by this change.
    pub cancelled: usize,
}

/// A GPU tile to draw.
#[derive(Debug, Clone)]
pub struct Drawable {
    pub tile: Arc<GpuTile>,
    /// Source area in the tile's pixels.
    pub src: Rect,
    /// Target area in document device pixels.
    pub dst: Rect,
    /// `false` for a fallback from another scale, which the GUI may filter smoothly.
    pub sharp: bool,
}

/// Everything needed to draw one frame.
#[derive(Debug, Clone, Default)]
pub struct Frame {
    /// Pages overlapping the viewport, for backgrounds and page numbers.
    pub pages: Vec<PageSlot>,
    /// Tiles in drawing order: fallbacks first, coarsest first, then sharp tiles.
    pub tiles: Vec<Drawable>,
    /// `true` once every visible tile is sharp, except tiles that failed to render.
    pub complete: bool,
}

/// The viewer core: layout, tile cache and render planning for one document.
///
/// It runs on the GUI thread and never blocks: it hands out [`Job`]s, takes
/// their [`Outcome`]s back and answers [`frame`](Self::frame) from the cache.
pub struct Viewer {
    config: Config,
    sizes: Vec<Size>,
    zoom: f32,
    device_scale: f32,
    layout: Layout,
    viewport: Rect,
    cache: TileCache,
    /// Jobs handed out and neither finished nor cancelled.
    issued: HashMap<RenderKey, Job>,
    /// Render tiles of the current scale the renderer could not produce.
    failed: HashSet<RenderKey>,
    visible: Vec<Want>,
    visible_keys: HashSet<RenderKey>,
    prefetch_rank: HashMap<RenderKey, usize>,
    /// Render tiles of other scales drawn as fallback in the last frame.
    in_use: HashSet<RenderKey>,
    clock: u64,
    next_job: u64,
    next_tile: u64,
}

impl Viewer {
    /// Creates a viewer for pages of `sizes` (in PDF points) at zoom 1.0 and
    /// device scale 1.0, with an empty viewport.
    ///
    /// # Panics
    ///
    /// Panics if `config.gpu_edge` is zero or does not divide `config.render_edge`.
    pub fn new(sizes: Vec<Size>, config: Config) -> Self {
        assert!(
            config.gpu_edge > 0 && config.render_edge.is_multiple_of(config.gpu_edge),
            "render_edge must be a multiple of gpu_edge"
        );
        let layout = Layout::new(&sizes, 1.0, f64::from(config.page_gap));
        Self {
            cache: TileCache::new(config.budget),
            config,
            sizes,
            zoom: 1.0,
            device_scale: 1.0,
            layout,
            viewport: Rect::default(),
            issued: HashMap::new(),
            failed: HashSet::new(),
            visible: Vec::new(),
            visible_keys: HashSet::new(),
            prefetch_rank: HashMap::new(),
            in_use: HashSet::new(),
            clock: 0,
            next_job: 0,
            next_tile: 0,
        }
    }

    /// Returns the configuration.
    pub fn config(&self) -> &Config {
        &self.config
    }

    /// Returns the current layout.
    pub fn layout(&self) -> &Layout {
        &self.layout
    }

    /// Returns the viewport in document device pixels.
    pub fn viewport(&self) -> Rect {
        self.viewport
    }

    /// Returns the zoom; 1.0 shows a PDF point as one logical pixel.
    pub fn zoom(&self) -> f32 {
        self.zoom
    }

    /// Returns device pixels per logical pixel.
    pub fn device_scale(&self) -> f32 {
        self.device_scale
    }

    /// Returns the render scale in device pixels per PDF point.
    pub fn scale(&self) -> f32 {
        self.zoom * self.device_scale
    }

    /// Returns the bytes of cached pixels.
    pub fn cache_bytes(&self) -> usize {
        self.cache.bytes()
    }

    /// Returns the number of cached render tiles.
    pub fn cached_tiles(&self) -> usize {
        self.cache.len()
    }

    /// Returns the number of jobs handed out and not finished.
    pub fn outstanding(&self) -> usize {
        self.issued.len()
    }

    /// Moves or resizes the viewport, given in document device pixels.
    ///
    /// The viewport is taken as is: scrolling stays with the GUI.
    pub fn set_viewport(&mut self, viewport: Rect) -> Plan {
        self.viewport = viewport;
        self.replan()
    }

    /// Changes the zoom so that the document point under `anchor` stays put.
    ///
    /// `anchor` is relative to the viewport's top-left corner, in device
    /// pixels. The viewport moves accordingly and is kept inside the
    /// document; read it back with [`viewport`](Self::viewport). The zoom is
    /// clamped to [`MIN_ZOOM`]..=[`MAX_ZOOM`]; non-finite values are ignored.
    /// Tiles of the previous zoom stay in the cache and serve as fallbacks.
    pub fn set_zoom(&mut self, zoom: f32, anchor: Point) -> Plan {
        let zoom = if zoom.is_finite() {
            zoom.clamp(MIN_ZOOM, MAX_ZOOM)
        } else {
            self.zoom
        };
        self.rescale(zoom, self.device_scale, anchor)
    }

    /// Changes device pixels per logical pixel, e.g. when the window moves to
    /// another monitor.
    ///
    /// The viewport is resized by the same factor and keeps its center. The
    /// value is clamped to [`MIN_DEVICE_SCALE`]..=[`MAX_DEVICE_SCALE`];
    /// non-finite values are ignored.
    pub fn set_device_scale(&mut self, device_scale: f32) -> Plan {
        let ds = if device_scale.is_finite() {
            device_scale.clamp(MIN_DEVICE_SCALE, MAX_DEVICE_SCALE)
        } else {
            self.device_scale
        };
        let center = Point::new(self.viewport.width / 2.0, self.viewport.height / 2.0);
        self.rescale(self.zoom, ds, center)
    }

    /// Changes the memory budget and evicts what no longer fits.
    pub fn set_budget(&mut self, bytes: usize) -> Plan {
        self.config.budget = bytes;
        self.cache.set_budget(bytes);
        let plan = self.replan();
        self.evict();
        plan
    }

    /// Takes back a job's result. Returns `true` if the frame may have changed.
    ///
    /// Results for another scale are dropped. A failed tile is not requested
    /// again at this scale.
    pub fn finish(&mut self, job: &Job, outcome: Outcome) -> bool {
        let key = job.key();
        if self.issued.get(&key).is_some_and(|j| j.id == job.id) {
            self.issued.remove(&key);
        }
        let current = key.has_scale(self.scale());
        match outcome {
            Outcome::Rendered(tile) => {
                if !current || self.cache.contains(&key) {
                    return false;
                }
                let Some(tiles) = gpu::split(&tile, key, self.config.gpu_edge, &mut self.next_tile)
                else {
                    self.failed.insert(key);
                    return false;
                };
                // A job reissued after a cancel that came too late would only render this again.
                if let Some(dup) = self.issued.remove(&key) {
                    dup.cancel.cancel();
                }
                self.cache.insert(key, tiles, self.clock);
                self.evict();
                true
            }
            Outcome::Cancelled => false,
            Outcome::Failed(_) => {
                if current {
                    self.failed.insert(key);
                }
                false
            }
        }
    }

    /// Returns the tiles to draw for the current viewport.
    ///
    /// Where a sharp tile is missing, cached tiles of other scales stand in,
    /// clipped to the gap and scaled to the current zoom.
    pub fn frame(&mut self) -> Frame {
        self.clock += 1;
        let vp = self.viewport;
        let pages: Vec<PageSlot> = self.layout.pages_in(vp).copied().collect();
        let mut sharp = Vec::new();
        let mut missing = Vec::new();
        let mut complete = true;
        for want in &self.visible {
            let Some(page) = self.layout.page(want.key.page) else {
                continue;
            };
            match self.cache.tiles(&want.key) {
                Some(tiles) => {
                    for t in tiles {
                        let (w, h) = (f64::from(t.width), f64::from(t.height));
                        let dst = Rect::new(
                            page.rect.x + f64::from(t.x),
                            page.rect.y + f64::from(t.y),
                            w,
                            h,
                        );
                        if dst.intersects(&vp) {
                            sharp.push(Drawable {
                                tile: Arc::clone(t),
                                src: Rect::new(0.0, 0.0, w, h),
                                dst,
                                sharp: true,
                            });
                        }
                    }
                }
                None => {
                    complete &= self.failed.contains(&want.key);
                    if let Some(clip) = want.rect.intersection(&vp) {
                        missing.push((want.key.page, clip));
                    }
                }
            }
        }
        self.in_use.clear();
        let mut fallback = fallbacks(
            &self.cache,
            &self.layout,
            self.scale(),
            &missing,
            &mut self.in_use,
        );
        for key in &self.in_use {
            self.cache.touch(key, self.clock);
        }
        // Worst first, so better stand-ins end up on top where they overlap.
        fallback.sort_by(|(a, da), (b, db)| {
            b.0.cmp(&a.0)
                .then(b.1.total_cmp(&a.1))
                .then(da.tile.id.cmp(&db.tile.id))
        });
        let tiles = fallback.into_iter().map(|(_, d)| d).chain(sharp).collect();
        Frame {
            pages,
            tiles,
            complete,
        }
    }

    /// Returns the ids of GPU tiles evicted since the last call, so the GUI
    /// can free their textures.
    pub fn drain_evicted(&mut self) -> Vec<u64> {
        self.cache.drain_evicted()
    }

    fn rescale(&mut self, zoom: f32, device_scale: f32, anchor: Point) -> Plan {
        let vp = self.viewport;
        let target = self
            .layout
            .to_page(Point::new(vp.x + anchor.x, vp.y + anchor.y));
        let ratio = f64::from(device_scale / self.device_scale);
        self.zoom = zoom;
        self.device_scale = device_scale;
        let scale = self.scale();
        let gap = f64::from(self.config.page_gap * device_scale);
        self.layout = Layout::new(&self.sizes, scale, gap);
        self.failed.retain(|k| k.has_scale(scale));
        let anchor = Point::new(anchor.x * ratio, anchor.y * ratio);
        let origin = target
            .and_then(|t| self.layout.from_page(t))
            .map_or(Point::default(), |p| {
                Point::new(p.x - anchor.x, p.y - anchor.y)
            });
        self.viewport = self.layout.clamp_viewport(Rect::new(
            origin.x,
            origin.y,
            vp.width * ratio,
            vp.height * ratio,
        ));
        self.replan()
    }

    fn replan(&mut self) -> Plan {
        self.clock += 1;
        let wanted = plan::wanted(
            &self.layout,
            self.viewport,
            self.config.render_edge,
            self.config.prefetch,
        );
        // Prefetch only what fits next to the visible tiles; otherwise new
        // prefetch tiles would evict older ones and be requested again forever.
        let mut bytes: usize = wanted.visible.iter().map(Want::bytes).sum();
        let mut prefetch = Vec::new();
        for want in wanted.prefetch {
            bytes = bytes.saturating_add(want.bytes());
            if bytes > self.config.budget {
                break;
            }
            prefetch.push(want);
        }
        self.visible_keys = wanted.visible.iter().map(|w| w.key).collect();
        self.prefetch_rank = prefetch
            .iter()
            .enumerate()
            .map(|(i, w)| (w.key, i))
            .collect();
        for w in wanted.visible.iter().chain(&prefetch) {
            self.cache.touch(&w.key, self.clock);
        }

        let mut cancelled = 0;
        let (visible_keys, prefetch_rank) = (&self.visible_keys, &self.prefetch_rank);
        self.issued.retain(|k, job| {
            let keep = visible_keys.contains(k) || prefetch_rank.contains_key(k);
            if !keep {
                job.cancel.cancel();
                cancelled += 1;
            }
            keep
        });

        let mut jobs = Vec::new();
        let ordered = wanted
            .visible
            .iter()
            .map(|w| (w, Priority::Visible))
            .chain(prefetch.iter().map(|w| (w, Priority::Neighbor)));
        for (want, priority) in ordered {
            if self.cache.contains(&want.key) || self.failed.contains(&want.key) {
                continue;
            }
            let next_job = &mut self.next_job;
            let job = self.issued.entry(want.key).or_insert_with(|| {
                *next_job += 1;
                Job {
                    id: *next_job,
                    request: want.key.request(priority),
                    cancel: CancelToken::new(),
                }
            });
            job.request.priority = priority;
            jobs.push(job.clone());
        }
        self.visible = wanted.visible;
        Plan { jobs, cancelled }
    }

    fn evict(&mut self) {
        let (visible, in_use, rank) = (&self.visible_keys, &self.in_use, &self.prefetch_rank);
        self.cache.evict(|k| {
            if visible.contains(k) || in_use.contains(k) {
                Retention::Protected
            } else if let Some(&r) = rank.get(k) {
                Retention::Prefetch(r)
            } else {
                Retention::Idle
            }
        });
    }
}

/// Ranks a stand-in scale `s` for the current scale `cur`; lower is better.
///
/// Any finer scale beats any coarser one: downscaled pixels stay crisp,
/// upscaled ones blur.
fn quality(s: f64, cur: f64) -> (u8, f64) {
    if s > cur { (0, s / cur) } else { (1, cur / s) }
}

/// Collects cached tiles of other scales that cover the `missing` areas.
fn fallbacks(
    cache: &TileCache,
    layout: &Layout,
    scale: f32,
    missing: &[(u32, Rect)],
    in_use: &mut HashSet<RenderKey>,
) -> Vec<((u8, f64), Drawable)> {
    let mut out = Vec::new();
    if missing.is_empty() {
        return out;
    }
    let cur = f64::from(scale);
    for (key, tiles) in cache.iter() {
        if key.has_scale(scale) {
            continue;
        }
        let Some(page) = layout.page(key.page) else {
            continue;
        };
        let s = f64::from(key.scale());
        let f = cur / s;
        let rank = quality(s, cur);
        for (_, clip) in missing.iter().filter(|(p, _)| *p == key.page) {
            for t in tiles {
                let full = Rect::new(
                    page.rect.x + f64::from(t.x) * f,
                    page.rect.y + f64::from(t.y) * f,
                    f64::from(t.width) * f,
                    f64::from(t.height) * f,
                );
                let Some(dst) = full.intersection(clip) else {
                    continue;
                };
                let src = Rect::new(
                    (dst.x - full.x) / f,
                    (dst.y - full.y) / f,
                    dst.width / f,
                    dst.height / f,
                );
                out.push((
                    rank,
                    Drawable {
                        tile: Arc::clone(t),
                        src,
                        dst,
                        sharp: false,
                    },
                ));
                in_use.insert(*key);
            }
        }
    }
    out
}
