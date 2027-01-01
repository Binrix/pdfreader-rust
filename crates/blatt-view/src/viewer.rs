//! The viewer state the GUI drives.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use blatt_render::{CancelToken, Priority, Size, Tile, TileGrid, TileRequest};

use crate::cache::{Retention, TileCache};
use crate::cover;
use crate::cover::Placement;
use crate::geom::{Point, Rect};
use crate::gpu::{self, GpuTile, PixelBuffer, RenderKey};
use crate::layout::{Arrangement, Layout, PageSlot, Spacing};
use crate::plan::{self, Want};

/// Smallest zoom [`Viewer::set_zoom`] accepts.
pub const MIN_ZOOM: f32 = 0.05;
/// Largest zoom [`Viewer::set_zoom`] accepts.
pub const MAX_ZOOM: f32 = 32.0;
/// Smallest device scale [`Viewer::set_device_scale`] accepts.
pub const MIN_DEVICE_SCALE: f32 = 0.25;
/// Largest device scale [`Viewer::set_device_scale`] accepts.
pub const MAX_DEVICE_SCALE: f32 = 8.0;
/// Longest side of a coarse page image in device pixels.
///
/// Larger pages get a lower coarse scale, so a poster-sized page does not
/// turn its stand-in into a huge render call.
pub const COARSE_MAX_EDGE: u32 = 2048;

/// Tuning of the viewer; the defaults are the values the tiles spike confirmed.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Config {
    /// Edge length of one render call in device pixels.
    pub render_edge: u32,
    /// Edge length of the tiles handed to the GPU; must divide `render_edge`.
    pub gpu_edge: u32,
    /// Space between rows of pages and around them, in logical pixels.
    pub page_gap: f32,
    /// Space between the two pages of a pair, in logical pixels.
    pub spine_gap: f32,
    /// How far the prefetch window reaches beyond each side of the viewport,
    /// in viewport sizes.
    pub prefetch: f64,
    /// Upper bound for cached pixels in bytes; visible tiles may exceed it.
    pub budget: usize,
    /// Zoom of the coarse page images that stand in for visible pages nothing
    /// else covers; 0 turns them off. Independent of the current zoom.
    pub coarse_zoom: f32,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            // Fewer, larger render calls are faster; smaller textures upload without stutter.
            render_edge: 1024,
            gpu_edge: 256,
            page_gap: 16.0,
            // Pictures that go across both pages stay recognizable.
            spine_gap: 4.0,
            // Motion-aware prefetch rendered 20-25 % more without filling a single gap.
            prefetch: 1.0,
            budget: 256 << 20,
            // With a 48 MB budget, zooming left up to 19 % white area without it.
            coarse_zoom: 0.5,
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
    /// Revision of the page that is to be rendered, as in [`RenderKey`].
    pub revision: u32,
    /// Edge length of the GPU tiles the result is cut into.
    pub gpu_edge: u32,
    /// Set by the viewer once the job is no longer wanted.
    pub cancel: CancelToken,
}

impl Job {
    /// Returns the render tile this job produces.
    pub fn key(&self) -> RenderKey {
        RenderKey::of(&self.request).at_revision(self.revision)
    }

    /// Cuts the tile rendered for this job into GPU tiles.
    ///
    /// Call this on the thread that has rendered the tile: copying megabytes of
    /// pixels takes a good part of a frame.
    pub fn cut<P: PixelBuffer>(&self, tile: &Tile) -> Outcome<P> {
        gpu::cut(tile, self.key(), self.gpu_edge).map_or_else(
            || Outcome::Failed("the renderer returned a tile of the wrong size".into()),
            Outcome::Rendered,
        )
    }
}

/// What came of a [`Job`].
#[derive(Debug)]
pub enum Outcome<P> {
    /// The tile in pieces, as [`Job::cut`] returns them.
    Rendered(Vec<Arc<GpuTile<P>>>),
    /// The renderer saw the cancel token and stopped.
    Cancelled,
    /// The renderer failed; the message is for logs.
    Failed(String),
}

/// A page that looks different from now on.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Revision {
    pub page: u32,
    /// Its new size in PDF points.
    pub size: Size,
    /// How far it has been turned clockwise compared with how it has looked until now.
    pub quarter_turns: u8,
}

/// What has become of the pages since they were shown last.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Revisions {
    /// If pages have come, gone or moved, where each of those that are there now was before.
    /// `None` for one that was not there.
    pub origins: Option<Vec<Option<u32>>>,
    /// The pages that look different, by the places they have now. Those that were not there
    /// before belong to them, because nobody else tells their size.
    pub pages: Vec<Revision>,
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
pub struct Drawable<P> {
    pub page: u32,
    /// Revision of the page that the pixels show, as in [`RenderKey`].
    pub revision: u32,
    pub tile: Arc<GpuTile<P>>,
    /// Source area in the tile's pixels.
    pub src: Rect,
    /// Target area in document device pixels.
    ///
    /// The borders between stand-ins rarely lie on whole pixels; round them
    /// outwards, or gaps as fine as a hair stay open.
    pub dst: Rect,
    /// `false` for a stand-in from another scale or an older revision of the page, which the GUI
    /// may filter smoothly.
    pub sharp: bool,
}

/// Everything needed to draw one frame.
#[derive(Debug, Clone)]
pub struct Frame<P> {
    /// Pages overlapping the viewport, for backgrounds and page numbers.
    pub pages: Vec<PageSlot>,
    /// Tiles in drawing order: stand-ins first, coarsest first, then sharp tiles.
    pub tiles: Vec<Drawable<P>>,
    /// `true` once every visible tile is sharp, except tiles that failed to
    /// render; always `false` for an empty viewport.
    pub complete: bool,
}

// Derived, it would ask for `P: Default`.
impl<P> Default for Frame<P> {
    fn default() -> Self {
        Self {
            pages: Vec::new(),
            tiles: Vec::new(),
            complete: false,
        }
    }
}

/// The viewer core: layout, tile cache and render planning for one document.
///
/// It never blocks: it hands out [`Job`]s, takes their [`Outcome`]s back and
/// answers [`frame`](Self::frame) from the cache. It is `Send`, so it can be
/// set up and plan the first page on another thread while the GUI starts.
///
/// `P` holds the pixels of the tiles, see [`PixelBuffer`].
pub struct Viewer<P> {
    config: Config,
    sizes: Vec<Size>,
    /// Which revision has changed each page last, for those that have been.
    revisions: HashMap<u32, u32>,
    /// Counts the revisions. Two pages that have been in the same place never share a number, so
    /// a tile that arrives late cannot get onto the wrong one.
    last_revision: u32,
    /// Whether there can be tiles of older revisions in the cache.
    has_old_revisions: bool,
    arrangement: Arrangement,
    zoom: f32,
    device_scale: f32,
    /// Height of the last viewport that had one, on which paged layouts depend.
    view_height: f64,
    layout: Layout,
    viewport: Rect,
    cache: TileCache<P>,
    /// Jobs handed out and neither finished nor cancelled.
    issued: HashMap<RenderKey, Job>,
    /// Keys of the last plan with a viewport, in its order.
    order: Vec<RenderKey>,
    /// Render tiles the renderer could not produce at the current levels.
    failed: HashSet<RenderKey>,
    visible: Vec<Want>,
    visible_keys: HashSet<RenderKey>,
    prefetch_rank: HashMap<RenderKey, usize>,
    /// Coarse page images the last plan asked for.
    coarse_wanted: HashSet<RenderKey>,
    /// Render tiles of other levels that fill a visible gap.
    in_use: HashSet<RenderKey>,
    clock: u64,
    next_job: u64,
}

impl<P> Viewer<P> {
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
            revisions: HashMap::new(),
            last_revision: 0,
            has_old_revisions: false,
            arrangement: Arrangement::default(),
            zoom: 1.0,
            device_scale: 1.0,
            view_height: 0.0,
            layout,
            viewport: Rect::default(),
            issued: HashMap::new(),
            order: Vec::new(),
            failed: HashSet::new(),
            visible: Vec::new(),
            visible_keys: HashSet::new(),
            prefetch_rank: HashMap::new(),
            coarse_wanted: HashSet::new(),
            in_use: HashSet::new(),
            clock: 0,
            next_job: 0,
        }
    }

    /// Returns the configuration.
    pub fn config(&self) -> &Config {
        &self.config
    }

    /// Returns the sizes of all pages in PDF points.
    pub fn sizes(&self) -> &[Size] {
        &self.sizes
    }

    /// Returns how the pages are to be arranged.
    pub fn arrangement(&self) -> Arrangement {
        self.arrangement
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

    /// Returns whether the view waits for this tile, so that its pixels go to
    /// the GPU as soon as it arrives.
    ///
    /// The priority of a job tells only what was in view when a worker took it.
    pub fn is_awaited(&self, key: &RenderKey) -> bool {
        self.visible_keys.contains(key) || self.coarse_wanted.contains(key)
    }

    /// Returns the key of the coarse page image of `page` at the current device scale.
    ///
    /// Returns `None` if coarse images are turned off or the page does not exist.
    pub fn coarse_key(&self, page: u32) -> Option<RenderKey> {
        let key = coarse_key(&self.sizes, &self.config, self.device_scale, page)?;
        Some(key.at_revision(self.revision(page)))
    }

    /// Returns the revision that has changed a page last, or 0 if none has.
    fn revision(&self, page: u32) -> u32 {
        self.revisions.get(&page).copied().unwrap_or_default()
    }

    /// Returns the jobs that the view still needs, as after every change of it.
    pub fn plan(&mut self) -> Plan {
        self.replan()
    }

    /// Sets zoom, device scale and viewport at once, without moving the viewport.
    ///
    /// This is the entry point before the window exists: plan with the
    /// geometry saved from the last run, so the first page renders while the
    /// GPU context is created. Once the real values are known, set them with
    /// this or the other setters; jobs and tiles that still fit are kept, and
    /// tiles of a wrongly guessed scale only ever serve as stand-ins. Zoom and
    /// device scale are clamped as in [`set_zoom`](Self::set_zoom) and
    /// [`set_device_scale`](Self::set_device_scale).
    pub fn set_view(&mut self, zoom: f32, device_scale: f32, viewport: Rect) -> Plan {
        let zoom = clamp_or(zoom, MIN_ZOOM, MAX_ZOOM, self.zoom);
        let ds = clamp_or(
            device_scale,
            MIN_DEVICE_SCALE,
            MAX_DEVICE_SCALE,
            self.device_scale,
        );
        if zoom != self.zoom || ds != self.device_scale {
            self.zoom = zoom;
            self.device_scale = ds;
            self.relayout();
        }
        self.viewport = self.with_room(viewport);
        self.replan()
    }

    /// Arranges the pages, sets zoom and device scale, and goes where `place` says, all at once.
    ///
    /// `place` gets the new layout and a viewport of `size` device pixels at the start of the
    /// document, and returns it at the right place. Tiles stay in the cache: they do not depend
    /// on the arrangement. Zoom and device scale are clamped as in [`set_view`](Self::set_view).
    pub fn arrange(
        &mut self,
        arrangement: Arrangement,
        zoom: f32,
        device_scale: f32,
        size: (f64, f64),
        place: impl FnOnce(&Layout, Rect) -> Rect,
    ) -> Plan {
        self.arrangement = arrangement;
        self.zoom = clamp_or(zoom, MIN_ZOOM, MAX_ZOOM, self.zoom);
        self.device_scale = clamp_or(
            device_scale,
            MIN_DEVICE_SCALE,
            MAX_DEVICE_SCALE,
            self.device_scale,
        );
        self.view_height = size.1;
        self.relayout();
        let start = Rect::new(0.0, 0.0, size.0, size.1);
        self.viewport = place(&self.layout, self.layout.clamp_to(start, 0));
        self.replan()
    }

    /// Moves or resizes the viewport, given in document device pixels.
    ///
    /// The viewport is taken as is: scrolling stays with the GUI. An empty
    /// viewport, as reported by a window that has no size yet, keeps the
    /// jobs already planned.
    ///
    /// In a paged arrangement the rows move when the height of the viewport changes. It then
    /// moves with the row that it shows, so read it back with [`viewport`](Self::viewport).
    pub fn set_viewport(&mut self, viewport: Rect) -> Plan {
        self.viewport = self.with_room(viewport);
        self.replan()
    }

    /// Changes the zoom so that the document point under `anchor` stays put.
    ///
    /// Gaps between pages do not grow with the zoom. A point in one keeps its distance to the
    /// closest page.
    ///
    /// `anchor` is relative to the viewport's top-left corner, in device
    /// pixels. The viewport moves accordingly and is kept inside the
    /// document; read it back with [`viewport`](Self::viewport). The zoom is
    /// clamped to [`MIN_ZOOM`]..=[`MAX_ZOOM`]; non-finite values are ignored.
    /// Tiles of the previous zoom stay in the cache and serve as stand-ins.
    pub fn set_zoom(&mut self, zoom: f32, anchor: Point) -> Plan {
        let zoom = clamp_or(zoom, MIN_ZOOM, MAX_ZOOM, self.zoom);
        self.rescale(zoom, self.device_scale, anchor)
    }

    /// Changes device pixels per logical pixel, e.g. when the window moves to
    /// another monitor.
    ///
    /// The viewport is resized by the same factor and keeps its center. The
    /// value is clamped to [`MIN_DEVICE_SCALE`]..=[`MAX_DEVICE_SCALE`];
    /// non-finite values are ignored.
    pub fn set_device_scale(&mut self, device_scale: f32) -> Plan {
        let ds = clamp_or(
            device_scale,
            MIN_DEVICE_SCALE,
            MAX_DEVICE_SCALE,
            self.device_scale,
        );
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
    pub fn finish(&mut self, job: &Job, outcome: Outcome<P>) -> bool {
        let key = job.key();
        if self.issued.get(&key).is_some_and(|j| j.id == job.id) {
            self.issued.remove(&key);
        }
        let current = self.is_current(&key);
        match outcome {
            Outcome::Rendered(tiles) => {
                if !current || self.cache.contains(&key) {
                    return false;
                }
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
    /// Where a sharp tile is missing, cached tiles of other levels stand in,
    /// clipped to the gap and scaled to the current zoom.
    pub fn frame(&mut self) -> Frame<P> {
        let vp = self.viewport;
        if vp.is_empty() {
            return Frame::default();
        }
        self.clock += 1;
        let pages: Vec<PageSlot> = self.layout.pages_in(vp).copied().collect();
        let mut sharp = Vec::new();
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
                                page: want.key.page,
                                revision: want.key.revision,
                                tile: Arc::clone(t),
                                src: Rect::new(0.0, 0.0, w, h),
                                dst,
                                sharp: true,
                            });
                        }
                    }
                }
                None => complete &= self.failed.contains(&want.key),
            }
        }
        let missing = self.missing();
        let cover = cover::scan(&self.cache, &self.layout, &missing, true);
        self.in_use = cover.in_use;
        for key in &self.in_use {
            self.cache.touch(key, self.clock);
        }
        self.drop_old_revisions();
        let mut fallback = cover.drawables;
        // Worst first, so better stand-ins end up on top where they overlap.
        fallback.sort_by(|(a, da), (b, db)| {
            let age = da.revision.cmp(&db.revision);
            cover::compare(*b, *a)
                .then(age)
                .then(da.tile.id.cmp(&db.tile.id))
        });
        let tiles = fallback.into_iter().map(|(_, d)| d).chain(sharp).collect();
        Frame {
            pages,
            tiles,
            complete,
        }
    }

    /// Returns `true` for keys whose results are kept: tiles of the current
    /// zoom level and coarse images of the current device scale, of pages as they are now.
    fn is_current(&self, key: &RenderKey) -> bool {
        self.is_latest(key) && key.is_level(self.scale(), self.config.render_edge)
            || self.coarse_key(key.page) == Some(*key)
    }

    /// Returns whether a key belongs to a page that exists, as it is now.
    fn is_latest(&self, key: &RenderKey) -> bool {
        (key.page as usize) < self.sizes.len() && key.revision == self.revision(key.page)
    }

    /// Drops the tiles that show how pages used to look, except for those that fill a gap.
    fn drop_old_revisions(&mut self) {
        if !self.has_old_revisions {
            return;
        }
        let (revisions, in_use) = (&self.revisions, &self.in_use);
        let is_old = |k: &RenderKey| k.revision != revisions.get(&k.page).copied().unwrap_or(0);
        self.cache.retain(|k| !is_old(k) || in_use.contains(k));
        self.has_old_revisions = in_use.iter().any(is_old);
    }

    fn relayout(&mut self) {
        let gap = |logical: f32| f64::from(logical * self.device_scale);
        let spacing = Spacing {
            gap: gap(self.config.page_gap),
            spine: gap(self.config.spine_gap),
            view_height: self.view_height,
        };
        self.layout = Layout::arranged(&self.sizes, self.scale(), self.arrangement, spacing);
        let failed = std::mem::take(&mut self.failed);
        self.failed = failed.into_iter().filter(|k| self.is_current(k)).collect();
    }

    /// Makes the rows of a paged arrangement as high as `viewport`, and returns it on the
    /// same row as before.
    fn with_room(&mut self, viewport: Rect) -> Rect {
        if viewport.is_empty() || viewport.height == self.view_height {
            return viewport;
        }
        self.view_height = viewport.height;
        let row = self.layout.row_in(viewport);
        let Some(page) = row
            .map(|row| row.pages.start)
            .filter(|_| self.arrangement.paged)
        else {
            return viewport;
        };
        let above = viewport.y - self.layout.room(page).y;
        self.relayout();
        let y = self.layout.room(page).y + above;
        self.layout.clamp_to(Rect { y, ..viewport }, page)
    }

    fn rescale(&mut self, zoom: f32, device_scale: f32, anchor: Point) -> Plan {
        let vp = self.viewport;
        let point = Point::new(vp.x + anchor.x, vp.y + anchor.y);
        let gap = self.layout.spacing().gap;
        // What part of the way from the closest page to the point leads through a gap.
        let in_gap = |at: f64, start: f64, end: f64| {
            (at - start).clamp(-gap, 0.0) + (at - end).clamp(0.0, gap)
        };
        let target = self.layout.to_page(point).and_then(|p| {
            let rect = self.layout.page(p.page)?.rect;
            let beside = in_gap(point.x, rect.x, rect.right());
            let below = in_gap(point.y, rect.y, rect.bottom());
            let on_page = Point::new(point.x - beside, point.y - below);
            Some((self.layout.to_page(on_page)?, beside, below))
        });
        let ratio = f64::from(device_scale / self.device_scale);
        self.zoom = zoom;
        self.device_scale = device_scale;
        self.view_height *= ratio;
        self.relayout();
        let anchor = Point::new(anchor.x * ratio, anchor.y * ratio);
        let origin = target
            .and_then(|(place, beside, below)| {
                let p = self.layout.from_page(place)?;
                Some(Point::new(p.x + beside * ratio, p.y + below * ratio))
            })
            .map_or(Point::default(), |p| {
                Point::new(p.x - anchor.x, p.y - anchor.y)
            });
        let viewport = Rect::new(origin.x, origin.y, vp.width * ratio, vp.height * ratio);
        let page = target.map_or(0, |(place, ..)| place.page);
        self.viewport = self.layout.clamp_to(viewport, page);
        self.replan()
    }

    /// Returns the key and visible part of each missing sharp tile.
    fn missing(&self) -> Vec<(RenderKey, Rect)> {
        self.visible
            .iter()
            .filter(|w| !self.cache.contains(&w.key))
            .filter_map(|w| Some((w.key, w.rect.intersection(&self.viewport)?)))
            .collect()
    }

    fn replan(&mut self) -> Plan {
        if self.viewport.is_empty() {
            // A window without a size yet must not throw away the jobs planned ahead of it.
            let jobs = self
                .order
                .iter()
                .filter_map(|k| self.issued.get(k).cloned())
                .collect();
            return Plan { jobs, cancelled: 0 };
        }
        self.clock += 1;
        let mut wanted = plan::wanted(
            &self.layout,
            self.viewport,
            self.config.render_edge,
            self.config.prefetch,
        );
        if !self.revisions.is_empty() {
            for want in wanted.visible.iter_mut().chain(&mut wanted.prefetch) {
                want.key = want.key.at_revision(self.revision(want.key.page));
            }
        }
        self.visible_keys = wanted.visible.iter().map(|w| w.key).collect();
        self.visible = wanted.visible;

        // Old levels that fill visible gaps must survive evictions until the
        // sharp tiles arrive, even before the next frame is drawn.
        let cover = cover::scan(&self.cache, &self.layout, &self.missing(), false);
        self.in_use = cover.in_use;
        let coarse: Vec<RenderKey> = cover
            .uncovered
            .iter()
            .filter_map(|&page| self.coarse_key(page))
            .filter(|k| !self.cache.contains(k) && !self.failed.contains(k))
            .collect();
        self.coarse_wanted = coarse.iter().copied().collect();

        // Prefetch only what fits next to everything that must stay; otherwise
        // new prefetch tiles would evict older ones that get requested again.
        let mut bytes: usize = self.visible.iter().map(Want::bytes).sum();
        bytes += self
            .in_use
            .iter()
            .map(|k| self.cache.bytes_of(k))
            .sum::<usize>();
        bytes += coarse.iter().map(|k| self.bytes_needed(k)).sum::<usize>();
        let mut prefetch = Vec::new();
        for want in wanted.prefetch {
            bytes = bytes.saturating_add(want.bytes());
            if bytes > self.config.budget {
                break;
            }
            prefetch.push(want);
        }
        self.prefetch_rank = prefetch
            .iter()
            .enumerate()
            .map(|(i, w)| (w.key, i))
            .collect();
        let touched = self
            .visible
            .iter()
            .chain(&prefetch)
            .map(|w| w.key)
            .chain(self.in_use.iter().copied());
        for key in touched.collect::<Vec<_>>() {
            self.cache.touch(&key, self.clock);
        }

        let mut cancelled = 0;
        let (visible_keys, prefetch_rank, coarse_wanted) =
            (&self.visible_keys, &self.prefetch_rank, &self.coarse_wanted);
        self.issued.retain(|k, job| {
            let keep = visible_keys.contains(k)
                || prefetch_rank.contains_key(k)
                || coarse_wanted.contains(k);
            if !keep {
                job.cancel.cancel();
                cancelled += 1;
            }
            keep
        });

        // A coarse image is one cheap call that ends all white on its page, so it goes first.
        let ordered: Vec<(RenderKey, Priority)> = coarse
            .iter()
            .map(|&k| (k, Priority::Visible))
            .chain(self.visible.iter().map(|w| (w.key, Priority::Visible)))
            .chain(prefetch.iter().map(|w| (w.key, Priority::Neighbor)))
            .collect();
        let mut jobs = Vec::new();
        for (key, priority) in ordered {
            if self.cache.contains(&key) || self.failed.contains(&key) {
                continue;
            }
            let (next_job, gpu_edge) = (&mut self.next_job, self.config.gpu_edge);
            let job = self.issued.entry(key).or_insert_with(|| {
                *next_job += 1;
                Job {
                    id: *next_job,
                    request: key.request(priority),
                    revision: key.revision,
                    gpu_edge,
                    cancel: CancelToken::new(),
                }
            });
            job.request.priority = priority;
            jobs.push(job.clone());
        }
        self.order = jobs.iter().map(Job::key).collect();
        Plan { jobs, cancelled }
    }

    fn evict(&mut self) {
        let (visible, in_use, rank) = (&self.visible_keys, &self.in_use, &self.prefetch_rank);
        let (sizes, config, ds) = (&self.sizes, &self.config, self.device_scale);
        let revisions = &self.revisions;
        let is_coarse = |k: &RenderKey| {
            let revision = revisions.get(&k.page).copied().unwrap_or_default();
            let coarse = coarse_key(sizes, config, ds, k.page);
            coarse.map(|coarse| coarse.at_revision(revision)) == Some(*k)
        };
        self.cache.evict(|k| {
            if visible.contains(k) || in_use.contains(k) {
                Retention::Protected
            } else if let Some(&r) = rank.get(k) {
                Retention::Prefetch(r)
            } else if is_coarse(k) {
                // Small, and useful again at any zoom.
                Retention::Spare
            } else {
                Retention::Idle
            }
        });
    }

    /// Returns the bytes a key's pixels will need once rendered.
    fn bytes_needed(&self, key: &RenderKey) -> usize {
        self.sizes.get(key.page as usize).map_or(0, |&size| {
            let grid = TileGrid::with_edge(size, key.scale(), key.edge);
            let (w, h) = grid.tile_size(key.col, key.row);
            w as usize * h as usize * 4
        })
    }
}

impl<P: PixelBuffer> Viewer<P> {
    /// Takes in that pages look different from now on, or are in other places, sets the zoom, and
    /// goes where `place` says, all at once.
    ///
    /// `place` gets the new layout and the old viewport, and returns it at the right place. The
    /// zoom is clamped as in [`set_view`](Self::set_view).
    ///
    /// All other pages keep their tiles, and take them along to their new place. What is in view
    /// of the revised ones is turned along and stands in until the new tiles are there, so nothing
    /// flickers. Results of jobs from before are dropped, also those for pages that have moved,
    /// and the plan asks for the new tiles at once: whoever cannot render them yet has to hold
    /// them back, and gets them again from [`plan`](Self::plan).
    pub fn revise(
        &mut self,
        revised: &Revisions,
        zoom: f32,
        place: impl FnOnce(&Layout, Rect) -> Rect,
    ) -> Plan {
        self.last_revision += 1;
        if let Some(origins) = &revised.origins {
            self.renumber(origins, &revised.pages);
        }
        for &Revision { page, size, .. } in &revised.pages {
            if let Some(old) = self.sizes.get_mut(page as usize) {
                *old = size;
                self.revisions.insert(page, self.last_revision);
            }
        }
        self.zoom = clamp_or(zoom, MIN_ZOOM, MAX_ZOOM, self.zoom);
        self.relayout();
        if !self.viewport.is_empty() {
            self.viewport = place(&self.layout, self.viewport);
        }
        for revision in &revised.pages {
            self.turn_tiles(revision);
        }
        self.has_old_revisions = true;
        self.replan()
    }

    /// Paints onto the tiles that stand in for those of a revised page until the new ones are
    /// there, so that a change can be seen before it has been rendered.
    ///
    /// `paint` gets each of them and returns its new pixels, or `None` if it stays as it is.
    pub fn paint(&mut self, page: u32, mut paint: impl FnMut(&GpuTile<P>) -> Option<P>) {
        let revision = self.revision(page);
        let old = |key: &RenderKey| key.page == page && key.revision != revision;
        for tile in self.cache.tiles_mut(old) {
            if let Some(pixels) = paint(tile) {
                *tile = Arc::new(tile.with_pixels(pixels));
            }
        }
    }

    /// Takes sizes, revisions and tiles of the pages from their `origins` to where they are now.
    /// The tiles of the `revised` ones are out of date there.
    fn renumber(&mut self, origins: &[Option<u32>], revised: &[Revision]) {
        let nowhere = Size {
            width: 1.0,
            height: 1.0,
        };
        let size = |from: &Option<u32>| self.sizes.get((*from)? as usize).copied();
        let sizes = origins.iter().map(|from| size(from).unwrap_or(nowhere));
        let sizes: Vec<Size> = sizes.collect();
        let places: HashMap<u32, u32> = (0..)
            .zip(origins)
            .filter_map(|(page, from)| Some(((*from)?, page)))
            .collect();
        let revised: HashSet<u32> = revised.iter().map(|revision| revision.page).collect();
        let (old, last) = (std::mem::take(&mut self.revisions), self.last_revision);
        let old_revision = |page: u32| old.get(&page).copied().unwrap_or_default();
        self.cache.rename(|mut key| {
            let page = *places.get(&key.page)?;
            let is_sharp = key.revision == old_revision(key.page) && !revised.contains(&page);
            if page != key.page && is_sharp {
                key.revision = last;
            }
            key.page = page;
            Some(key)
        });
        self.revisions = (0..)
            .zip(origins)
            .map(|(page, from)| match from {
                Some(from) if *from == page => (page, old_revision(page)),
                _ => (page, last),
            })
            .filter(|(_, revision)| *revision != 0)
            .collect();
        self.sizes = sizes;
        // Without a viewport, the plan would name them again.
        let mut issued = std::mem::take(&mut self.issued);
        issued.retain(|key, job| {
            let is_current = self.is_latest(key);
            if !is_current {
                job.cancel.cancel();
            }
            is_current
        });
        self.issued = issued;
    }

    /// Turns the tiles of a page that are needed to fill what is in view of it now, and drops
    /// all others.
    fn turn_tiles(&mut self, revision: &Revision) {
        let mut entries = self.cache.take_page(revision.page);
        let Some(slot) = self.layout.page(revision.page) else {
            return;
        };
        let Some(clip) = slot.rect.intersection(&self.viewport) else {
            return;
        };
        cover::sort(&mut entries, f64::from(self.scale()));
        let mut turned = Vec::new();
        for level in entries.chunk_by(|(a, _), (b, _)| cover::belong_together(a, b)) {
            let (first, _) = &level[0];
            let grid = TileGrid::with_edge(slot.size, first.scale(), first.edge);
            let now = (grid.width_px, grid.height_px);
            let before = match revision.quarter_turns % 2 {
                0 => now,
                _ => (now.1, now.0),
            };
            let placement = Placement::new(slot, first);
            let mut covered = 0.0;
            for (key, tiles) in level {
                let mut kept = Vec::new();
                for tile in tiles {
                    let area = tile.area_after(revision.quarter_turns, before);
                    if let Some(part) = placement.place(area).intersection(&clip) {
                        covered += part.width * part.height;
                        kept.push(match revision.quarter_turns % 4 {
                            0 => Arc::clone(tile),
                            turns => Arc::new(tile.turned(turns, before)),
                        });
                    }
                }
                // Row by row, as they have been cut.
                kept.sort_unstable_by_key(|tile| (tile.y, tile.x));
                if !kept.is_empty() {
                    turned.push((*key, kept));
                }
            }
            if covered > clip.width * clip.height - cover::ROUNDING {
                break;
            }
        }
        for (key, tiles) in turned {
            self.cache.insert(key, tiles, self.clock);
        }
    }
}

/// Returns the key of the coarse image of `page` at device scale `ds`, before any revision.
fn coarse_key(sizes: &[Size], config: &Config, ds: f32, page: u32) -> Option<RenderKey> {
    let size = *sizes.get(page as usize)?;
    if config.coarse_zoom.is_nan() || config.coarse_zoom <= 0.0 {
        return None;
    }
    let longest = size.width.max(size.height).max(1.0);
    let scale = (config.coarse_zoom * ds).min(COARSE_MAX_EDGE as f32 / longest);
    let grid = TileGrid::whole_page(size, scale);
    Some(RenderKey::new(page, scale, grid.edge, 0, 0))
}

/// Clamps `v` to `lo..=hi`, falling back to `current` for non-finite values.
fn clamp_or(v: f32, lo: f32, hi: f32, current: f32) -> f32 {
    if v.is_finite() {
        v.clamp(lo, hi)
    } else {
        current
    }
}
