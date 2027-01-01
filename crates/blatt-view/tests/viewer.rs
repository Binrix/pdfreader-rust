//! Viewer behaviour against a fake renderer.
//!
//! Except for the worker test, jobs run synchronously in plan order, so every
//! test is deterministic.

use std::fmt;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc::{self, Sender};
use std::sync::{Arc, Weak};
use std::time::Duration;

use blatt_render::{CancelToken, PdfFile, Priority, Renderer, Size, Tile, TileGrid, TileRequest};
use blatt_view::{
    Arrangement, COARSE_MAX_EDGE, Config, Drawable, Frame, GpuTile, Job, JobQueue, Outcome, Plan,
    Point, Rect, Revision, Revisions, Viewer,
};

const PAGE: Size = Size {
    width: 100.0,
    height: 140.0,
};

#[derive(Debug)]
struct FakeError;

impl fmt::Display for FakeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("fake render failure")
    }
}

impl std::error::Error for FakeError {}

/// Renders pixels that encode their own page position, see [`pixel`].
#[derive(Default)]
struct Fake {
    calls: AtomicUsize,
    fail_page: Option<u32>,
}

fn pixel(page: u32, x: u32, y: u32) -> [u8; 4] {
    [(x % 251) as u8, (y % 251) as u8, page as u8, 255]
}

impl Renderer for Fake {
    type Doc = Vec<Size>;
    type Error = FakeError;

    fn open(&self, _file: &PdfFile) -> Result<Vec<Size>, FakeError> {
        Err(FakeError)
    }

    fn page_count(&self, doc: &Vec<Size>) -> u32 {
        doc.len() as u32
    }

    fn page_size(&self, doc: &Vec<Size>, page: u32) -> Result<Size, FakeError> {
        doc.get(page as usize).copied().ok_or(FakeError)
    }

    fn render_tile(
        &self,
        doc: &Vec<Size>,
        req: &TileRequest,
        cancel: &CancelToken,
    ) -> Result<Option<Tile>, FakeError> {
        if cancel.is_cancelled() {
            return Ok(None);
        }
        self.calls.fetch_add(1, Ordering::Relaxed);
        if self.fail_page == Some(req.page) {
            return Err(FakeError);
        }
        let grid = TileGrid::with_edge(self.page_size(doc, req.page)?, req.scale, req.edge);
        let (width, height) = grid.tile_size(req.col, req.row);
        let mut rgba = Vec::with_capacity((width * height * 4) as usize);
        for y in 0..height {
            for x in 0..width {
                let (px, py) = (req.col * req.edge + x, req.row * req.edge + y);
                rgba.extend_from_slice(&pixel(req.page, px, py));
            }
        }
        Ok(Some(Tile {
            page: req.page,
            scale: req.scale,
            edge: req.edge,
            col: req.col,
            row: req.row,
            width,
            height,
            rgba,
        }))
    }
}

/// Small tiles keep the tests fast; the ratio of render to GPU edge matches the default.
fn config() -> Config {
    Config {
        render_edge: 64,
        gpu_edge: 16,
        page_gap: 10.0,
        spine_gap: 4.0,
        prefetch: 1.0,
        budget: usize::MAX,
        // Most tests look at the tile path alone; coarse images have their own tests.
        coarse_zoom: 0.0,
    }
}

fn coarse() -> Config {
    Config {
        coarse_zoom: 0.5,
        ..config()
    }
}

struct Env {
    fake: Fake,
    doc: Vec<Size>,
    viewer: Viewer<Vec<u8>>,
}

impl Env {
    /// Pages of 100 × 140 pt; at zoom 1 page `i` spans x 10..110 and y `10 + 150 i` + 140.
    fn new(pages: usize, config: Config) -> Self {
        Self::with_pages(vec![PAGE; pages], config)
    }

    fn with_pages(doc: Vec<Size>, config: Config) -> Self {
        Self {
            fake: Fake::default(),
            viewer: Viewer::new(doc.clone(), config),
            doc,
        }
    }

    fn render(&self, job: &Job) -> Outcome<Vec<u8>> {
        match self.fake.render_tile(&self.doc, &job.request, &job.cancel) {
            Ok(Some(tile)) => job.cut(&tile),
            Ok(None) => Outcome::Cancelled,
            Err(e) => Outcome::Failed(e.to_string()),
        }
    }

    fn run(&mut self, plan: &Plan) {
        for job in &plan.jobs {
            let outcome = self.render(job);
            self.viewer.finish(job, outcome);
        }
    }

    fn calls(&self) -> usize {
        self.fake.calls.load(Ordering::Relaxed)
    }
}

fn area(r: Option<Rect>) -> f64 {
    r.map_or(0.0, |r| r.width * r.height)
}

/// Area of the viewport covered by page content.
fn page_area(frame: &Frame<Vec<u8>>, vp: Rect) -> f64 {
    frame
        .pages
        .iter()
        .map(|p| area(p.rect.intersection(&vp)))
        .sum()
}

/// Area of the viewport covered by tiles; tiles of one scale never overlap.
fn tile_area(frame: &Frame<Vec<u8>>, vp: Rect, scale: Option<f32>) -> f64 {
    frame
        .tiles
        .iter()
        .filter(|d| scale.is_none_or(|s| d.tile.scale == s))
        .map(|d| area(d.dst.intersection(&vp)))
        .sum()
}

#[test]
fn renders_at_device_resolution() {
    let mut e = Env::new(
        3,
        Config {
            coarse_zoom: 0.0,
            ..Config::default()
        },
    );
    e.viewer.set_device_scale(1.25);
    e.viewer.set_zoom(1.5, Point::default());
    let plan = e.viewer.set_viewport(Rect::new(0.0, 0.0, 800.0, 600.0));
    assert!(!plan.jobs.is_empty());
    for job in &plan.jobs {
        assert_eq!(job.request.scale, 1.875);
        assert_eq!(job.request.edge, 1024);
    }
    let page = e.viewer.layout().pages()[0].rect;
    assert_eq!((page.width, page.height), (188.0, 263.0));
    // The gap of 16 logical pixels becomes 20 device pixels.
    assert_eq!(page.y, 20.0);
}

#[test]
fn visible_jobs_come_first_nearest_first() {
    let mut e = Env::new(10, config());
    let plan = e.viewer.set_viewport(Rect::new(0.0, 160.0, 120.0, 100.0));
    let visible = plan
        .jobs
        .iter()
        .take_while(|j| j.request.priority == Priority::Visible)
        .count();
    assert_eq!(visible, 4);
    assert!(plan.jobs.len() > visible);
    assert!(
        plan.jobs[visible..]
            .iter()
            .all(|j| j.request.priority == Priority::Neighbor)
    );
    // The tile at the top left of page 1 is closest to the viewport center (60, 210).
    let first = &plan.jobs[0].request;
    assert_eq!((first.page, first.col, first.row), (1, 0, 0));
}

#[test]
fn cached_tiles_are_drawn_and_not_requested_again() {
    let mut e = Env::new(10, config());
    let vp = Rect::new(0.0, 160.0, 120.0, 100.0);
    let plan = e.viewer.set_viewport(vp);
    e.run(&plan);
    assert_eq!(e.calls(), plan.jobs.len());
    assert!(e.viewer.set_viewport(vp).jobs.is_empty());
    let frame = e.viewer.frame();
    assert!(frame.complete);
    assert!(frame.tiles.iter().all(|d| d.sharp));
    assert_eq!(page_area(&frame, vp), 100.0 * 100.0);
    assert_eq!(tile_area(&frame, vp, None), page_area(&frame, vp));
    // GPU tiles hold 16 px; source and target have the same size.
    assert!(
        frame.tiles.iter().all(|d| d.tile.width <= 16
            && d.src.width == d.dst.width
            && d.src.height == d.dst.height)
    );
}

#[test]
fn scrolling_away_cancels_stale_jobs() {
    let mut e = Env::new(10, config());
    let first = e.viewer.set_viewport(Rect::new(0.0, 0.0, 120.0, 100.0));
    let far = e.viewer.set_viewport(Rect::new(0.0, 1200.0, 120.0, 100.0));
    assert_eq!(far.cancelled, first.jobs.len());
    assert!(first.jobs.iter().all(|j| j.cancel.is_cancelled()));
    let newest = first.jobs.iter().map(|j| j.id).max().unwrap();
    assert!(
        far.jobs
            .iter()
            .all(|j| !j.cancel.is_cancelled() && j.id > newest)
    );
    // Workers that pick up the stale jobs anyway stop at once.
    e.run(&first);
    assert_eq!(e.calls(), 0);
    assert_eq!(e.viewer.outstanding(), far.jobs.len());
}

#[test]
fn small_scroll_keeps_jobs_still_wanted() {
    let mut e = Env::new(10, config());
    let a = e.viewer.set_viewport(Rect::new(0.0, 160.0, 120.0, 100.0));
    let b = e.viewer.set_viewport(Rect::new(0.0, 175.0, 120.0, 100.0));
    let mut shared = 0;
    for job in &b.jobs {
        assert!(!job.cancel.is_cancelled());
        if let Some(old) = a.jobs.iter().find(|o| o.key() == job.key()) {
            assert_eq!(old.id, job.id);
            shared += 1;
        }
    }
    assert!(shared >= 4);
    assert_eq!(b.cancelled, a.jobs.len() - shared);
}

#[test]
fn zoom_shows_scaled_old_tiles_until_sharp() {
    let mut e = Env::new(3, config());
    let plan = e.viewer.set_viewport(Rect::new(0.0, 0.0, 120.0, 160.0));
    e.run(&plan);
    let plan = e.viewer.set_zoom(2.0, Point::new(60.0, 80.0));
    let vp = e.viewer.viewport();
    // Page point (50, 70) sits at (60, 80) before and, with the gap of 10 px, at (110, 150) after.
    assert_eq!(vp, Rect::new(50.0, 70.0, 120.0, 160.0));

    let frame = e.viewer.frame();
    assert!(!frame.complete);
    assert!(!frame.tiles.is_empty());
    for d in &frame.tiles {
        assert!(!d.sharp);
        assert_eq!(d.tile.scale, 1.0);
        assert!((d.dst.width - 2.0 * d.src.width).abs() < 1e-9);
        assert!((d.dst.height - 2.0 * d.src.height).abs() < 1e-9);
    }
    assert_eq!(tile_area(&frame, vp, None), page_area(&frame, vp));

    e.run(&plan);
    let frame = e.viewer.frame();
    assert!(frame.complete);
    assert!(frame.tiles.iter().all(|d| d.sharp && d.tile.scale == 2.0));
    assert_eq!(tile_area(&frame, vp, None), page_area(&frame, vp));
}

#[test]
fn zoom_keeps_the_point_under_the_anchor() {
    let mut e = Env::new(10, config());
    e.viewer.set_viewport(Rect::new(0.0, 300.0, 120.0, 100.0));
    let anchor = Point::new(30.0, 40.0);
    let before = e.viewer.layout().to_page(Point::new(30.0, 340.0)).unwrap();
    e.viewer.set_zoom(1.5, anchor);
    let vp = e.viewer.viewport();
    let after = e
        .viewer
        .layout()
        .to_page(Point::new(vp.x + anchor.x, vp.y + anchor.y))
        .unwrap();
    assert_eq!(after.page, before.page);
    // The origin is rounded to whole device pixels.
    assert!((after.x - before.x).abs() <= 0.5 / 1.5);
    assert!((after.y - before.y).abs() <= 0.5 / 1.5);
}

/// Returns an environment showing `vp` at zoom 1, with the tiles of other zooms in the cache.
///
/// Each of `levels` is a zoom and the viewport its tiles were rendered for, without prefetch.
fn zoomed_from(doc: Vec<Size>, levels: &[(f32, Rect)], vp: Rect) -> Env {
    let config = Config {
        prefetch: 0.0,
        ..config()
    };
    let mut e = Env::with_pages(doc, config);
    for &(zoom, vp) in levels {
        e.viewer.set_zoom(zoom, Point::default());
        let plan = e.viewer.set_viewport(vp);
        e.run(&plan);
    }
    e.viewer.set_zoom(1.0, Point::default());
    let plan = e.viewer.set_viewport(vp);
    assert!(!plan.jobs.is_empty());
    e
}

/// Zoom levels of the tiles of a frame, in drawing order.
fn levels(frame: &Frame<Vec<u8>>) -> Vec<f32> {
    let mut scales: Vec<f32> = frame.tiles.iter().map(|d| d.tile.scale).collect();
    scales.dedup();
    scales
}

/// Asserts that the center of every pixel that shows a page is inside a tile.
fn assert_no_holes(frame: &Frame<Vec<u8>>, vp: Rect) {
    for y in 0..vp.height as u32 {
        for x in 0..vp.width as u32 {
            let (x, y) = (vp.x + f64::from(x) + 0.5, vp.y + f64::from(y) + 0.5);
            let inside = |r: Rect| x >= r.x && x < r.right() && y >= r.y && y < r.bottom();
            // Stand-ins are meant to be rounded outwards.
            let outwards = |r: Rect| {
                let (left, top) = (r.x.floor(), r.y.floor());
                Rect::new(left, top, r.right().ceil() - left, r.bottom().ceil() - top)
            };
            assert!(
                !frame.pages.iter().any(|p| inside(p.rect))
                    || frame.tiles.iter().any(|d| inside(outwards(d.dst))),
                "hole at ({x}, {y})"
            );
        }
    }
}

#[test]
fn only_the_best_level_is_drawn_if_it_fills_the_gap() {
    let vp = Rect::new(0.0, 0.0, 120.0, 160.0);
    let mut e = zoomed_from(
        vec![PAGE; 2],
        &[
            (0.5, Rect::new(0.0, 0.0, 200.0, 400.0)),
            (3.0, Rect::new(0.0, 0.0, 400.0, 500.0)),
            (2.0, Rect::new(0.0, 0.0, 300.0, 400.0)),
        ],
        vp,
    );
    let frame = e.viewer.frame();
    assert_eq!(levels(&frame), [2.0]);
    assert_eq!(tile_area(&frame, vp, None), page_area(&frame, vp));

    // What is hidden does not have to stay.
    e.viewer.set_budget(1);
    let frame = e.viewer.frame();
    assert_eq!(levels(&frame), [2.0]);
    assert_eq!(tile_area(&frame, vp, None), page_area(&frame, vp));
    e.viewer.set_zoom(0.5, Point::default());
    let plan = e.viewer.set_viewport(Rect::new(0.0, 0.0, 120.0, 160.0));
    assert!(
        !plan.jobs.is_empty(),
        "the old tiles of this level are gone"
    );
}

#[test]
fn worse_levels_fill_what_the_best_one_leaves_open() {
    let vp = Rect::new(0.0, 0.0, 120.0, 160.0);
    let mut e = zoomed_from(
        vec![PAGE; 2],
        &[
            (0.25, Rect::new(0.0, 0.0, 200.0, 400.0)),
            (0.5, Rect::new(0.0, 0.0, 200.0, 400.0)),
            // The first 96 of 100 x 140 points.
            (2.0, Rect::new(0.0, 0.0, 150.0, 150.0)),
        ],
        vp,
    );
    let frame = e.viewer.frame();
    // Better levels on top, and nothing below the first one that fills the rest.
    assert_eq!(levels(&frame), [0.5, 2.0]);
    assert_eq!(tile_area(&frame, vp, Some(2.0)), 96.0 * 96.0);
    // Every gap decides for itself: the first tile needs no second level.
    assert_eq!(
        tile_area(&frame, vp, Some(0.5)),
        page_area(&frame, vp) - 64.0 * 64.0
    );
    assert_no_holes(&frame, vp);
}

#[test]
fn a_small_hole_in_the_best_level_is_noticed() {
    let everything = Rect::new(0.0, 0.0, 300.0, 400.0);
    // Two columns of pixels of the missing tile below are in view, less area than the
    // rounding at page edges may cost.
    let vp = Rect::new(10.0, 10.0, 34.0, 64.0);
    let mut e = zoomed_from(vec![PAGE], &[(0.5, everything)], vp);
    e.viewer.set_zoom(2.0, Point::default());
    let plan = e.viewer.set_viewport(everything);
    let hole = |job: &&Job| (job.request.col, job.request.row) == (1, 0);
    assert_eq!(plan.jobs.iter().filter(hole).count(), 1);
    for job in plan.jobs.iter().filter(|job| !hole(job)) {
        let outcome = e.render(job);
        e.viewer.finish(job, outcome);
    }
    e.viewer.set_zoom(1.0, Point::default());
    e.viewer.set_viewport(vp);
    let frame = e.viewer.frame();
    assert_eq!(levels(&frame), [0.5, 2.0]);
    assert_no_holes(&frame, vp);
}

#[test]
fn stand_ins_reach_the_edge_of_pages_whose_size_was_rounded_up() {
    // 100.3 x 140.7 pixels become 101 x 141 at zoom 1, but 201 x 282 at zoom 2.
    let page = Size {
        width: 100.3,
        height: 140.7,
    };
    let vp = Rect::new(0.0, 0.0, 121.0, 161.0);
    let everything = Rect::new(0.0, 0.0, 400.0, 500.0);
    let mut e = zoomed_from(vec![page], &[(0.5, everything), (2.0, everything)], vp);
    let frame = e.viewer.frame();
    assert_eq!(levels(&frame), [2.0]);
    let open = page_area(&frame, vp) - tile_area(&frame, vp, None);
    assert!(open.abs() < 1e-6, "{open} square pixels");
    // The last pixels of the old tiles end up in the last pixels of the page.
    let last = |d: &&Drawable<Vec<u8>>| (d.tile.x + d.tile.width, d.tile.y + d.tile.height);
    let corner = frame.tiles.iter().max_by_key(last).unwrap();
    assert_eq!(last(&corner), (201, 282));
    let page = frame.pages[0].rect;
    assert!((corner.dst.right() - page.right()).abs() < 1e-9);
    assert!((corner.dst.bottom() - page.bottom()).abs() < 1e-9);
    assert_no_holes(&frame, vp);
}

#[test]
fn a_tile_prefetched_and_then_scrolled_to_is_awaited() {
    let mut e = Env::new(10, config());
    let plan = e.viewer.set_viewport(Rect::new(0.0, 0.0, 120.0, 100.0));
    let ahead = plan
        .jobs
        .iter()
        .find(|j| j.request.priority == Priority::Neighbor)
        .unwrap();
    assert!(e.viewer.is_awaited(&plan.jobs[0].key()));
    assert!(!e.viewer.is_awaited(&ahead.key()));
    let page = e.viewer.layout().pages()[ahead.request.page as usize].rect;
    let top = page.y + f64::from(ahead.request.row * ahead.request.edge);
    e.viewer.set_viewport(Rect::new(0.0, top, 120.0, 100.0));
    assert!(e.viewer.is_awaited(&ahead.key()));
}

#[test]
fn budget_bounds_the_cache_while_scrolling() {
    let budget = 200_000;
    let mut e = Env::new(30, Config { budget, ..config() });
    let mut shown = Vec::new();
    for step in 0..60 {
        let vp = Rect::new(0.0, f64::from(step) * 70.0, 120.0, 100.0);
        let plan = e.viewer.set_viewport(vp);
        e.run(&plan);
        let frame = e.viewer.frame();
        assert!(frame.complete, "step {step}");
        assert_eq!(tile_area(&frame, vp, None), page_area(&frame, vp));
        assert!(e.viewer.cache_bytes() <= budget, "step {step}");
        shown.extend(frame.tiles.iter().map(|d| Arc::downgrade(&d.tile)));
    }
    assert!(shown.iter().any(|tile| tile.upgrade().is_none()));
}

#[test]
fn prefetch_shrinks_to_the_budget() {
    // The four visible tiles of page 1 hold 100 × 128 pixels.
    let visible = 100 * 128 * 4;
    let mut e = Env::new(
        10,
        Config {
            budget: visible,
            ..config()
        },
    );
    let plan = e.viewer.set_viewport(Rect::new(0.0, 160.0, 120.0, 100.0));
    assert_eq!(plan.jobs.len(), 4);
    assert!(
        plan.jobs
            .iter()
            .all(|j| j.request.priority == Priority::Visible)
    );
}

#[test]
fn visible_tiles_stay_even_over_budget() {
    let mut e = Env::new(
        10,
        Config {
            budget: 1,
            ..config()
        },
    );
    let plan = e.viewer.set_viewport(Rect::new(0.0, 160.0, 120.0, 100.0));
    e.run(&plan);
    assert!(e.viewer.frame().complete);
    assert_eq!(e.viewer.cache_bytes(), 100 * 128 * 4);
}

#[test]
fn gpu_tiles_carry_the_right_pixels() {
    let page = Size {
        width: 600.0,
        height: 300.0,
    };
    let mut e = Env::with_pages(
        vec![page],
        Config {
            coarse_zoom: 0.0,
            ..Config::default()
        },
    );
    let plan = e.viewer.set_viewport(Rect::new(0.0, 0.0, 700.0, 400.0));
    assert_eq!(plan.jobs.len(), 1);
    e.run(&plan);
    let frame = e.viewer.frame();
    assert_eq!(frame.tiles.len(), 3 * 2);
    let corner = frame
        .tiles
        .iter()
        .find(|d| (d.tile.x, d.tile.y) == (512, 256))
        .unwrap();
    assert_eq!((corner.tile.width, corner.tile.height), (88, 44));
    assert_eq!(&corner.tile.pixels[..4], &pixel(0, 512, 256));
    assert_eq!(
        &corner.tile.pixels[corner.tile.pixels.len() - 4..],
        &pixel(0, 599, 299)
    );
    // Page 0 starts at the 16 px gap.
    assert_eq!((corner.dst.x, corner.dst.y), (16.0 + 512.0, 16.0 + 256.0));
}

#[test]
fn failed_tiles_are_not_retried_at_the_same_scale() {
    let mut e = Env::new(3, config());
    e.fake.fail_page = Some(1);
    let vp = Rect::new(0.0, 0.0, 120.0, 300.0);
    let plan = e.viewer.set_viewport(vp);
    assert!(plan.jobs.iter().any(|j| j.request.page == 1));
    e.run(&plan);
    assert!(e.viewer.set_viewport(vp).jobs.is_empty());
    let frame = e.viewer.frame();
    assert!(frame.complete);
    assert!(frame.tiles.iter().all(|d| d.page != 1));

    let plan = e.viewer.set_zoom(1.25, Point::default());
    assert!(plan.jobs.iter().any(|j| j.request.page == 1));
}

#[test]
fn late_tiles_of_an_old_zoom_are_dropped() {
    let mut e = Env::new(3, config());
    let plan = e.viewer.set_viewport(Rect::new(0.0, 0.0, 120.0, 160.0));
    e.viewer.set_zoom(2.0, Point::default());
    for job in &plan.jobs {
        let tile = e
            .fake
            .render_tile(&e.doc, &job.request, &CancelToken::new())
            .unwrap()
            .unwrap();
        assert!(!e.viewer.finish(job, job.cut(&tile)));
    }
    assert_eq!(e.viewer.cache_bytes(), 0);
}

#[test]
fn device_scale_change_keeps_the_center() {
    let mut e = Env::new(10, config());
    e.viewer.set_viewport(Rect::new(0.0, 300.0, 120.0, 100.0));
    let before = e.viewer.layout().to_page(Point::new(60.0, 350.0)).unwrap();
    let plan = e.viewer.set_device_scale(2.0);
    let vp = e.viewer.viewport();
    assert_eq!((vp.width, vp.height), (240.0, 200.0));
    let after = e.viewer.layout().to_page(vp.center()).unwrap();
    assert_eq!(after.page, before.page);
    assert!((after.y - before.y).abs() <= 0.5);
    assert!(plan.jobs.iter().all(|j| j.request.scale == 2.0));
}

/// Renders jobs until the queue is closed or nobody takes the results any more.
fn work(fake: &Fake, doc: &Vec<Size>, queue: &JobQueue, done: &Sender<(Job, Outcome<Vec<u8>>)>) {
    while let Some(job) = queue.pop() {
        let outcome = match fake.render_tile(doc, &job.request, &job.cancel) {
            Ok(Some(tile)) => job.cut(&tile),
            Ok(None) => Outcome::Cancelled,
            Err(e) => Outcome::Failed(e.to_string()),
        };
        if done.send((job, outcome)).is_err() {
            break;
        }
    }
}

#[test]
fn workers_render_until_the_view_is_complete() {
    let fake = Fake::default();
    let doc = vec![PAGE; 20];
    let queue = JobQueue::new();
    let mut viewer = Viewer::<Vec<u8>>::new(doc.clone(), config());
    let (tx, rx) = mpsc::channel();

    std::thread::scope(|s| {
        for _ in 0..2 {
            let tx = tx.clone();
            let (fake, doc, queue) = (&fake, &doc, &queue);
            s.spawn(move || work(fake, doc, queue, &tx));
        }
        queue.replace(viewer.set_viewport(Rect::new(0.0, 0.0, 120.0, 100.0)).jobs);
        let mut received = 0;
        while viewer.outstanding() > 0 {
            let (job, outcome) = rx
                .recv_timeout(Duration::from_secs(10))
                .expect("workers stalled");
            viewer.finish(&job, outcome);
            queue.complete(&job);
            received += 1;
            if received == 3 {
                // Scroll while jobs are in flight; stale ones get cancelled.
                queue.replace(
                    viewer
                        .set_viewport(Rect::new(0.0, 1500.0, 120.0, 100.0))
                        .jobs,
                );
            }
        }
        queue.close();
    });
    // Stale jobs may still have been running when the view became complete.
    for (job, outcome) in rx.try_iter() {
        viewer.finish(&job, outcome);
        queue.complete(&job);
    }

    let frame = viewer.frame();
    assert!(frame.complete);
    assert_eq!(queue.running(), 0);
    assert_eq!(viewer.outstanding(), 0);
    let vp = viewer.viewport();
    assert_eq!(tile_area(&frame, vp, None), page_area(&frame, vp));
}

fn ids(plan: &Plan) -> Vec<u64> {
    plan.jobs.iter().map(|j| j.id).collect()
}

#[test]
fn empty_viewport_keeps_planned_jobs() {
    let mut e = Env::new(10, config());
    let ahead = e
        .viewer
        .set_view(1.0, 1.25, Rect::new(0.0, 0.0, 150.0, 125.0));
    assert!(!ahead.jobs.is_empty());

    // The window exists but has no size yet.
    let empty = e.viewer.set_viewport(Rect::default());
    assert_eq!(empty.cancelled, 0);
    assert_eq!(ids(&empty), ids(&ahead));
    assert!(ahead.jobs.iter().all(|j| !j.cancel.is_cancelled()));

    let first = &ahead.jobs[0];
    let outcome = e.render(first);
    e.viewer.finish(first, outcome);
    let again = e.viewer.set_viewport(Rect::default());
    assert_eq!(ids(&again), ids(&ahead)[1..]);
    assert!(!e.viewer.frame().complete);
}

#[test]
fn planning_ahead_keeps_what_the_real_window_still_needs() {
    let mut e = Env::new(10, config());
    let ahead = e
        .viewer
        .set_view(1.0, 1.25, Rect::new(0.0, 0.0, 150.0, 125.0));
    let half = ahead.jobs.len() / 2;
    e.run(&Plan {
        jobs: ahead.jobs[..half].to_vec(),
        cancelled: 0,
    });

    // The real window turns out a little larger, at the guessed scale.
    let real = e
        .viewer
        .set_view(1.0, 1.25, Rect::new(0.0, 0.0, 160.0, 140.0));
    let mut kept = 0;
    for job in &real.jobs {
        assert!(
            ahead.jobs[..half]
                .iter()
                .all(|done| done.key() != job.key())
        );
        if let Some(old) = ahead.jobs[half..].iter().find(|o| o.key() == job.key()) {
            assert_eq!(old.id, job.id);
            assert!(!old.cancel.is_cancelled());
            kept += 1;
        }
    }
    assert!(kept > 0);
    e.run(&real);
    assert!(e.viewer.frame().complete);
}

#[test]
fn wrongly_guessed_scale_never_counts_as_sharp() {
    let mut e = Env::new(10, config());
    let ahead = e
        .viewer
        .set_view(1.0, 1.0, Rect::new(0.0, 0.0, 120.0, 100.0));
    let (late, done) = ahead.jobs.split_last().unwrap();
    for job in done {
        let outcome = e.render(job);
        e.viewer.finish(job, outcome);
    }

    // The display turns out to be scaled to 125 %.
    let real = e
        .viewer
        .set_view(1.0, 1.25, Rect::new(0.0, 0.0, 150.0, 125.0));
    assert!(real.jobs.iter().all(|j| j.request.scale == 1.25));
    assert!(late.cancel.is_cancelled());
    let tile = e
        .fake
        .render_tile(&e.doc, &late.request, &CancelToken::new())
        .unwrap()
        .unwrap();
    assert!(!e.viewer.finish(late, late.cut(&tile)));

    let frame = e.viewer.frame();
    assert!(!frame.complete);
    assert!(!frame.tiles.is_empty());
    assert!(frame.tiles.iter().all(|d| !d.sharp && d.tile.scale == 1.0));

    e.run(&real);
    let frame = e.viewer.frame();
    assert!(frame.complete);
    assert!(frame.tiles.iter().all(|d| d.sharp && d.tile.scale == 1.25));
}

#[test]
fn coarse_images_come_first_for_uncovered_visible_pages() {
    let mut e = Env::new(10, coarse());
    // The end of page 0 and the start of page 1; page 0 is closer to the center.
    let vp = Rect::new(0.0, 100.0, 120.0, 100.0);
    let plan = e.viewer.set_viewport(vp);
    let n = plan
        .jobs
        .iter()
        .take_while(|j| j.request.edge != 64)
        .count();
    let coarse = &plan.jobs[..n];
    let pages: Vec<u32> = coarse.iter().map(|j| j.request.page).collect();
    assert_eq!(pages, [0, 1]);
    for job in coarse {
        // 100 x 140 pt at 50 %: one call for the whole page.
        assert_eq!((job.request.scale, job.request.edge), (0.5, 70));
        assert_eq!(job.request.priority, Priority::Visible);
    }
    assert!(plan.jobs[n..].iter().all(|j| j.request.edge == 64));

    for job in coarse {
        let outcome = e.render(job);
        e.viewer.finish(job, outcome);
    }
    let frame = e.viewer.frame();
    assert!(!frame.complete);
    assert_eq!(tile_area(&frame, vp, Some(0.5)), page_area(&frame, vp));

    let again = e.viewer.set_viewport(vp);
    assert!(again.jobs.iter().all(|j| j.request.edge == 64));
    e.run(&again);
    let frame = e.viewer.frame();
    assert!(frame.complete);
    assert!(frame.tiles.iter().all(|d| d.sharp));
}

#[test]
fn coarse_images_are_skipped_where_old_tiles_cover() {
    let mut e = Env::new(10, coarse());
    let plan = e.viewer.set_viewport(Rect::new(0.0, 160.0, 120.0, 100.0));
    for job in &plan.jobs {
        let outcome = if job.request.edge == 64 {
            e.render(job)
        } else {
            Outcome::Cancelled
        };
        e.viewer.finish(job, outcome);
    }
    assert!(e.viewer.frame().complete);
    let zoomed = e.viewer.set_zoom(1.25, Point::new(60.0, 50.0));
    assert!(!zoomed.jobs.is_empty());
    assert!(zoomed.jobs.iter().all(|j| j.request.edge == 64));
}

#[test]
fn coarse_images_do_not_depend_on_the_zoom() {
    let mut e = Env::new(10, coarse());
    let plan = e.viewer.set_viewport(Rect::new(0.0, 160.0, 120.0, 100.0));
    let key = e.viewer.coarse_key(1).unwrap();
    assert!(plan.jobs.iter().any(|j| j.key() == key));
    e.run(&plan);
    for zoom in [1.25, 2.0, 3.0, 0.5] {
        let plan = e.viewer.set_zoom(zoom, Point::new(60.0, 50.0));
        assert_eq!(e.viewer.coarse_key(1), Some(key));
        assert!(plan.jobs.iter().all(|j| j.key() != key));
    }
}

#[test]
fn coarse_images_follow_the_device_scale_but_stay_small() {
    let a4 = Size {
        width: 595.0,
        height: 842.0,
    };
    let mut viewer = Viewer::<Vec<u8>>::new(vec![a4], Config::default());
    viewer.set_device_scale(1.25);
    let key = viewer.coarse_key(0).unwrap();
    assert_eq!(key.scale(), 0.625);
    assert_eq!(key.edge, (842.0f32 * 0.625).ceil() as u32);

    let poster = Size {
        width: 14_400.0,
        height: 7_200.0,
    };
    let viewer = Viewer::<Vec<u8>>::new(vec![poster], Config::default());
    assert!(viewer.coarse_key(0).unwrap().edge <= COARSE_MAX_EDGE + 1);

    let off = Viewer::<Vec<u8>>::new(vec![a4], config());
    assert_eq!(off.coarse_key(0), None);
}

#[test]
fn old_level_survives_a_tight_budget_while_it_fills_a_gap() {
    let mut e = Env::new(
        3,
        Config {
            budget: 1,
            ..config()
        },
    );
    let plan = e.viewer.set_viewport(Rect::new(0.0, 0.0, 120.0, 160.0));
    e.run(&plan);
    let old: Vec<Weak<GpuTile<Vec<u8>>>> = e
        .viewer
        .frame()
        .tiles
        .iter()
        .map(|d| Arc::downgrade(&d.tile))
        .collect();
    assert!(!old.is_empty());

    let plan = e.viewer.set_zoom(2.0, Point::new(60.0, 80.0));
    let vp = e.viewer.viewport();
    // Each delivery evicts against the budget before the next frame is drawn.
    let (first, rest) = plan.jobs.split_first().unwrap();
    let outcome = e.render(first);
    e.viewer.finish(first, outcome);
    let frame = e.viewer.frame();
    assert!(!frame.complete);
    assert!(frame.tiles.iter().any(|d| d.sharp));
    assert!(frame.tiles.iter().any(|d| !d.sharp));
    assert_eq!(tile_area(&frame, vp, None), page_area(&frame, vp));
    drop(frame);

    for job in rest {
        let outcome = e.render(job);
        e.viewer.finish(job, outcome);
        let frame = e.viewer.frame();
        assert_eq!(tile_area(&frame, vp, None), page_area(&frame, vp));
    }
    assert!(e.viewer.frame().complete);

    // Once the new level is complete, the old one is free to go.
    e.viewer.set_budget(1);
    assert!(old.iter().all(|tile| tile.upgrade().is_none()));
}

#[test]
fn viewer_can_move_between_threads() {
    fn assert_send<T: Send>() {}
    assert_send::<Viewer<Vec<u8>>>();
}

/// An environment with two pages per row, and only one row in view if `paged`.
fn pairs(pages: usize, paged: bool, size: (f64, f64)) -> (Env, Plan) {
    let mut env = Env::new(pages, config());
    let arrangement = Arrangement {
        pairs: true,
        paged,
        ..Arrangement::default()
    };
    let plan = env
        .viewer
        .arrange(arrangement, 1.0, 1.0, size, |_, start| start);
    (env, plan)
}

#[test]
fn both_pages_of_a_pair_are_drawn_on_whole_pixels() {
    let (mut env, plan) = pairs(6, false, (500.0, 100.0));
    env.run(&plan);
    for zoom in [0.7, 1.3, 2.9] {
        let plan = env.viewer.set_zoom(zoom, Point::new(300.0, 40.0));
        env.run(&plan);
        let frame = env.viewer.frame();
        assert!(frame.complete);
        assert!(frame.pages.iter().any(|p| p.index % 2 == 1));
        for d in &frame.tiles {
            assert!(d.sharp && d.dst.x.fract() == 0.0 && d.dst.y.fract() == 0.0);
        }
    }
}

#[test]
fn zooming_keeps_the_point_under_the_mouse_on_either_page() {
    for paged in [false, true] {
        // Narrow enough to scroll in both directions.
        let (mut env, _) = pairs(6, paged, (90.0, 70.0));
        env.viewer.set_zoom(3.0, Point::new(45.0, 35.0));
        let right = env.viewer.layout().pages()[3].rect;
        let view = Rect::new(right.x - 30.0, right.y + 100.0, 90.0, 70.0);
        env.viewer.set_viewport(view);
        for (x, on_page) in [(5.0, 2), (75.0, 3)] {
            let place = |viewer: &Viewer<Vec<u8>>| {
                let v = viewer.viewport();
                let at = Point::new(v.x + x, v.y + 20.0);
                viewer.layout().to_page(at).unwrap()
            };
            let before = place(&env.viewer);
            assert_eq!(before.page, on_page);
            for zoom in [4.0, 9.0, 3.0] {
                env.viewer.set_zoom(zoom, Point::new(x, 20.0));
                let now = place(&env.viewer);
                assert_eq!(now.page, on_page);
                let near = |a: f64, b: f64| (a - b).abs() < 1.0;
                assert!(near(now.x, before.x) && near(now.y, before.y), "{now:?}");
            }
        }
        // Between the pages, the gap stays under the mouse.
        let spine = Point::new(28.0, 20.0);
        for zoom in [8.0, 3.5, 12.0] {
            env.viewer.set_zoom(zoom, spine);
            let v = env.viewer.viewport();
            let right = env.viewer.layout().pages()[3].rect;
            assert!((right.x - v.x - 30.0).abs() <= 1.0, "{zoom}");
        }
    }
}

#[test]
fn a_paged_view_turns_to_pages_that_are_ready() {
    let size = (300.0, 200.0);
    let (mut env, plan) = pairs(20, true, size);
    env.run(&plan);
    for row in 1..10 {
        let layout = env.viewer.layout();
        let view = layout.clamp_to(Rect::new(0.0, 0.0, size.0, size.1), 2 * row);
        let plan = env.viewer.set_viewport(view);
        let frame = env.viewer.frame();
        let pages: Vec<u32> = frame.pages.iter().map(|p| p.index).collect();
        assert_eq!(pages, [2 * row, 2 * row + 1]);
        assert!(frame.complete, "row {row}");
        env.run(&plan);
    }
}

#[test]
fn a_paged_view_stays_on_its_row_when_its_height_changes() {
    let (mut env, _) = pairs(20, true, (300.0, 200.0));
    let on = |viewer: &Viewer<Vec<u8>>| viewer.layout().row_in(viewer.viewport()).unwrap().pages;
    let layout = env.viewer.layout();
    let view = layout.clamp_to(Rect::new(0.0, 0.0, 300.0, 200.0), 8);
    env.viewer.set_viewport(view);
    for height in [500.0, 90.0, 1000.0, 200.0] {
        let old = env.viewer.viewport();
        env.viewer.set_viewport(Rect { height, ..old });
        assert_eq!(on(&env.viewer), 8..10);
        assert_eq!(env.viewer.viewport().height, height);
        assert_eq!(env.viewer.frame().pages.len(), 2);
    }
    env.viewer.set_device_scale(2.0);
    assert_eq!(on(&env.viewer), 8..10);
    assert_eq!(env.viewer.viewport().height, 400.0);
    env.viewer.set_viewport(Rect::default());
    assert_eq!(env.viewer.layout().room(8).height, 400.0);
}

#[test]
fn another_arrangement_keeps_the_tiles() {
    let (mut env, plan) = pairs(6, false, (300.0, 150.0));
    env.run(&plan);
    let calls = env.fake.calls.load(Ordering::Relaxed);
    let single = Arrangement::default();
    let plan = env
        .viewer
        .arrange(single, 1.0, 1.0, (300.0, 150.0), |_, start| start);
    assert!(env.viewer.frame().complete);
    env.run(&plan);
    let back = Arrangement {
        pairs: true,
        ..single
    };
    env.viewer
        .arrange(back, 1.0, 1.0, (300.0, 150.0), |_, start| start);
    assert!(env.viewer.frame().complete);
    assert!(env.fake.calls.load(Ordering::Relaxed) <= calls + 20);
}

/// Turns pages by a quarter clockwise, or by more, and stays where the view is.
fn turn(e: &mut Env, pages: &[u32], quarter_turns: u8) -> Plan {
    let pages: Vec<Revision> = pages
        .iter()
        .map(|&page| {
            let Size { width, height } = e.doc[page as usize];
            let size = match quarter_turns % 2 {
                0 => Size { width, height },
                _ => Size {
                    width: height,
                    height: width,
                },
            };
            e.doc[page as usize] = size;
            Revision {
                page,
                size,
                quarter_turns,
            }
        })
        .collect();
    let revised = Revisions {
        origins: None,
        pages,
    };
    let zoom = e.viewer.zoom();
    e.viewer.revise(&revised, zoom, |_, viewport| viewport)
}

/// Puts the pages into another order, without those that are not in it. `None` stands for a page
/// that was not there, and `turned` are to be turned to the right in their new places.
fn reorder(e: &mut Env, origins: &[Option<u32>], turned: &[u32]) -> Plan {
    let on_its_side = Size {
        width: PAGE.height,
        height: PAGE.width,
    };
    let pages = (0..).zip(origins).filter_map(|(page, from)| {
        let is_turned = turned.contains(&page);
        (from.is_none() || is_turned).then_some(Revision {
            page,
            size: if is_turned { on_its_side } else { PAGE },
            quarter_turns: u8::from(is_turned),
        })
    });
    let revised = Revisions {
        origins: Some(origins.to_vec()),
        pages: pages.collect(),
    };
    e.doc = (0..origins.len() as u32)
        .map(|page| {
            if turned.contains(&page) {
                on_its_side
            } else {
                PAGE
            }
        })
        .collect();
    let zoom = e.viewer.zoom();
    e.viewer.revise(&revised, zoom, |_, viewport| viewport)
}

/// Returns which page the pixels in the place of `page` have been rendered from.
fn pictured(frame: &Frame<Vec<u8>>, page: u32) -> Vec<u8> {
    let tiles = frame.tiles.iter().filter(|d| d.page == page);
    let mut pages: Vec<u8> = tiles.map(|d| d.tile.pixels[2]).collect();
    pages.dedup();
    pages
}

/// Checks that the tiles of a page show it turned clockwise, `size` being its pixels before.
fn assert_turned(frame: &Frame<Vec<u8>>, page: u32, quarter_turns: u8, size: (u32, u32)) {
    let tiles = frame.tiles.iter().filter(|d| d.page == page);
    let mut pixels = 0;
    for Drawable { tile, .. } in tiles {
        for (i, found) in tile.pixels.as_chunks::<4>().0.iter().enumerate() {
            let (x, y) = (i as u32 % tile.width, i as u32 / tile.width);
            let (x, y) = (tile.x + x, tile.y + y);
            let (x, y) = match quarter_turns {
                0 => (x, y),
                1 => (y, size.1 - 1 - x),
                2 => (size.0 - 1 - x, size.1 - 1 - y),
                _ => (size.0 - 1 - y, x),
            };
            assert_eq!(*found, pixel(page, x, y));
            pixels += 1;
        }
    }
    assert!(pixels > 0, "nothing of page {page} is shown");
}

fn tile_ids(frame: &Frame<Vec<u8>>, page: u32) -> Vec<u64> {
    let tiles = frame.tiles.iter().filter(|d| d.page == page);
    let mut ids: Vec<u64> = tiles.map(|d| d.tile.id).collect();
    ids.sort_unstable();
    ids
}

#[test]
fn a_turned_page_shows_its_old_tiles_until_the_new_ones_are_there() {
    for quarter_turns in [1, 2, 3] {
        let mut e = Env::new(4, coarse());
        let vp = Rect::new(0.0, 0.0, 160.0, 460.0);
        let plan = e.viewer.set_viewport(vp);
        e.run(&plan);
        let before = e.viewer.frame();
        assert!(before.complete);
        let calls = e.calls();

        let plan = turn(&mut e, &[1], quarter_turns);
        assert!(
            plan.jobs
                .iter()
                .all(|j| (j.request.page, j.revision) == (1, 1))
        );
        // Tiles of the coarse level would only be needed if something were open.
        assert!(plan.jobs.iter().all(|j| j.request.edge == 64));
        let frame = e.viewer.frame();
        assert!(!frame.complete);
        assert_no_holes(&frame, vp);
        assert_turned(&frame, 1, quarter_turns, (100, 140));
        let of_page = |d: &&Drawable<Vec<u8>>| d.page == 1;
        assert!(frame.tiles.iter().filter(of_page).all(|d| !d.sharp));
        for page in [0, 2] {
            assert_eq!(tile_ids(&frame, page), tile_ids(&before, page));
        }

        e.run(&plan);
        let frame = e.viewer.frame();
        assert!(frame.complete && frame.tiles.iter().all(|d| d.sharp));
        assert_turned(&frame, 1, 0, (0, 0));
        // Nothing else has been rendered again, and nothing old is left.
        assert_eq!(e.calls(), calls + plan.jobs.len());
        let cached = e.viewer.cached_tiles();
        assert!(e.viewer.plan().jobs.is_empty());
        e.viewer.frame();
        assert_eq!(e.viewer.cached_tiles(), cached);
        // Every page, and the coarse images of the two others that have been in view.
        assert_eq!(e.viewer.cache_bytes(), 4 * 100 * 140 * 4 + 2 * 50 * 70 * 4);
    }
}

#[test]
fn turning_on_before_the_new_tiles_are_there_adds_up() {
    let mut e = Env::new(3, coarse());
    let vp = Rect::new(0.0, 0.0, 160.0, 460.0);
    let plan = e.viewer.set_viewport(vp);
    e.run(&plan);
    let first = turn(&mut e, &[1, 2], 1);
    let late = e.render(&first.jobs[0]);
    let second = turn(&mut e, &[1], 1);
    // The first ones are of no use any more, although the page has the same size as in the end.
    assert!(
        first
            .jobs
            .iter()
            .filter(|j| j.request.page == 1)
            .all(|j| j.cancel.is_cancelled())
    );
    assert!(
        second
            .jobs
            .iter()
            .any(|j| j.request.page == 2 && j.revision == 1)
    );
    assert!(!e.viewer.finish(&first.jobs[0], late));
    let frame = e.viewer.frame();
    assert_no_holes(&frame, vp);
    assert_turned(&frame, 1, 2, (100, 140));
    assert_turned(&frame, 2, 1, (100, 140));

    // Only one of the new tiles is there when the page is turned back.
    let outcome = e.render(&second.jobs[0]);
    e.viewer.finish(&second.jobs[0], outcome);
    turn(&mut e, &[1], 2);
    let frame = e.viewer.frame();
    assert_no_holes(&frame, vp);
}

#[test]
fn results_from_before_a_turn_are_dropped() {
    let mut e = Env::new(1, config());
    let plan = e.viewer.set_viewport(Rect::new(0.0, 0.0, 120.0, 160.0));
    let late: Vec<_> = plan.jobs.iter().map(|job| (job, e.render(job))).collect();
    // The same size and so the same tiles.
    let new = turn(&mut e, &[0], 2);
    for (job, outcome) in late {
        assert!(!e.viewer.finish(job, outcome));
    }
    assert_eq!((e.viewer.cached_tiles(), new.jobs.len()), (0, 6));
    // A page that could not be rendered gets another chance.
    e.viewer
        .finish(&new.jobs[0], Outcome::Failed("broken".into()));
    assert_eq!(e.viewer.plan().jobs.len(), 5);
    assert_eq!(turn(&mut e, &[0], 2).jobs.len(), 6);
}

#[test]
fn only_what_is_in_view_is_turned_along() {
    let size = Size {
        width: 400.0,
        height: 900.0,
    };
    let vp = Rect::new(10.0, 10.0, 200.0, 300.0);
    // The view shows the former lower left corner afterwards, of which there are no tiles yet.
    for (config, is_covered) in [(coarse(), true), (config(), false)] {
        let mut e = Env::with_pages(vec![size; 2], config);
        let plan = e.viewer.set_viewport(vp);
        e.run(&plan);
        let plan = turn(&mut e, &[0], 1);
        let frame = e.viewer.frame();
        // The coarse image has been turned along as well.
        let share = tile_area(&frame, vp, None) / page_area(&frame, vp);
        assert_eq!(share > 0.99, is_covered, "{share}");
        assert!(plan.jobs[0].request.edge == 64);
        assert!(e.viewer.cache_bytes() <= (200 + 32) * (300 + 32) * 4);
    }
}

#[test]
fn a_page_with_other_contents_keeps_its_old_tiles_as_they_are() {
    let mut e = Env::new(2, coarse());
    let vp = Rect::new(0.0, 0.0, 120.0, 300.0);
    let plan = e.viewer.set_viewport(vp);
    e.run(&plan);
    let before = e.viewer.frame();
    let plan = turn(&mut e, &[0], 0);
    assert!(!plan.jobs.is_empty() && plan.jobs.iter().all(|j| j.request.page == 0));
    let frame = e.viewer.frame();
    for page in [0, 1] {
        assert_eq!(tile_ids(&frame, page), tile_ids(&before, page));
    }
    // While zooming, they still stand in.
    let plan = e.viewer.set_zoom(1.5, Point::default());
    let vp = e.viewer.viewport();
    assert_no_holes(&e.viewer.frame(), vp);
    e.run(&plan);
    assert!(e.viewer.frame().complete);
}

#[test]
fn pages_take_their_tiles_along() {
    let mut e = Env::new(5, coarse());
    let vp = Rect::new(0.0, 0.0, 160.0, 460.0);
    let plan = e.viewer.set_viewport(vp);
    e.run(&plan);
    let before = e.viewer.frame();
    let calls = e.calls();

    // The second one goes, and the first one moves behind the third.
    let plan = reorder(&mut e, &[Some(2), Some(0), Some(3), Some(4)], &[]);
    let frame = e.viewer.frame();
    assert_eq!(e.viewer.layout().pages().len(), 4);
    assert_no_holes(&frame, vp);
    for (page, from) in [(0, 2), (1, 0), (2, 3)] {
        assert_eq!(pictured(&frame, page), [from]);
    }
    assert_eq!(tile_ids(&frame, 0), tile_ids(&before, 2));
    assert!(frame.complete && frame.tiles.iter().all(|d| d.sharp));
    // What had not been rendered before is still missing, and nothing else.
    e.run(&plan);
    assert!(plan.jobs.iter().all(|j| j.request.page == 3));
    assert_eq!(e.calls(), calls + plan.jobs.len());
    // The tiles of the page that has gone are gone as well.
    e.viewer.set_budget(usize::MAX);
    let bytes = e.viewer.cache_bytes();
    assert!(bytes <= 4 * (100 * 140 + 50 * 70) * 4, "{bytes}");

    // It comes back, and is all there is to render.
    let plan = reorder(&mut e, &[Some(1), None, Some(0), Some(2), Some(3)], &[]);
    let frame = e.viewer.frame();
    assert_eq!(pictured(&frame, 0), [0]);
    assert_eq!(pictured(&frame, 1), []);
    assert_eq!(pictured(&frame, 2), [2]);
    let visible = |j: &&Job| j.request.priority == Priority::Visible;
    assert!(plan.jobs.iter().any(|j| visible(&j)));
    let mut visible = plan.jobs.iter().filter(visible);
    assert!(visible.all(|j| j.request.page == 1));
}

#[test]
fn late_tiles_never_get_onto_another_page() {
    let mut e = Env::new(4, config());
    let vp = Rect::new(0.0, 0.0, 120.0, 620.0);
    let plan = e.viewer.set_viewport(vp);
    let late: Vec<_> = plan.jobs.iter().map(|job| (job, e.render(job))).collect();
    let new = reorder(&mut e, &[Some(0), Some(2), Some(3)], &[]);
    let mut taken = Vec::new();
    for (job, outcome) in late {
        if e.viewer.finish(job, outcome) {
            taken.push(job.request.page);
        } else {
            assert!(job.cancel.is_cancelled());
        }
    }
    // The first page is where it was, so its tiles are right.
    assert!(!taken.is_empty() && taken.iter().all(|&page| page == 0));
    assert_eq!(pictured(&e.viewer.frame(), 0), [0]);
    assert!(new.jobs.iter().any(|j| j.request.page == 1));

    // The same after going back and forth, when the places are the same as in the beginning.
    let first = reorder(&mut e, &[Some(1), Some(0), Some(2)], &[]);
    let late: Vec<_> = first.jobs.iter().map(|job| (job, e.render(job))).collect();
    reorder(&mut e, &[Some(1), Some(0), Some(2)], &[]);
    for (job, outcome) in late {
        let is_same = job.request.page == 2;
        assert_eq!(e.viewer.finish(job, outcome), is_same, "{:?}", job.request);
    }
}

#[test]
fn a_page_can_be_turned_and_moved_at_once() {
    let mut e = Env::new(3, config());
    let vp = Rect::new(0.0, 0.0, 160.0, 460.0);
    let plan = e.viewer.set_viewport(vp);
    e.run(&plan);
    let plan = reorder(&mut e, &[Some(2), Some(0), Some(1)], &[1]);
    let frame = e.viewer.frame();
    assert_no_holes(&frame, vp);
    // The old tiles stand in, and only those of this page are out of date.
    assert!(frame.tiles.iter().all(|d| d.sharp == (d.page != 1)));
    assert!(!plan.jobs.is_empty() && plan.jobs.iter().all(|j| j.request.page == 1));
    assert_eq!(pictured(&frame, 1), [0]);
    e.run(&plan);
    assert!(e.viewer.frame().complete);
}

#[test]
fn nothing_is_left_over_from_before_while_there_is_no_view() {
    let mut e = Env::new(3, config());
    let plan = e.viewer.set_viewport(Rect::new(0.0, 0.0, 120.0, 460.0));
    assert!(!plan.jobs.is_empty());
    e.viewer.set_viewport(Rect::default());
    let plan = reorder(&mut e, &[Some(0), Some(2)], &[]);
    assert!(plan.jobs.iter().all(|j| j.request.page == 0));
}

#[test]
fn a_change_is_painted_onto_the_old_tiles_until_the_new_ones_are_there() {
    let mut e = Env::new(4, coarse());
    let vp = Rect::new(0.0, 0.0, 160.0, 460.0);
    let plan = e.viewer.set_viewport(vp);
    e.run(&plan);
    let before = e.viewer.frame();
    // Nothing stands in for anything yet.
    e.viewer.paint(1, |_| panic!("no tile is out of date"));

    let plan = turn(&mut e, &[1], 0);
    // The upper half of the page turns red.
    let paint = |tile: &GpuTile<Vec<u8>>| {
        (tile.y < 64).then(|| [255, 0, 0, 255].repeat(tile.pixels.len() / 4))
    };
    e.viewer.paint(1, paint);
    let frame = e.viewer.frame();
    assert_no_holes(&frame, vp);
    for page in [0, 2] {
        assert_eq!(tile_ids(&frame, page), tile_ids(&before, page));
    }
    for d in frame.tiles.iter().filter(|d| d.page == 1) {
        let old = before.tiles.iter().find(|old| old.tile.id == d.tile.id);
        // Painted tiles have to get to the GPU, and all others stay there.
        assert_eq!(old.is_none(), d.tile.y < 64);
        assert_eq!(d.tile.pixels[..2] == [255, 0], d.tile.y < 64);
    }
    // The next change comes before the new tiles, and the first one stays visible.
    let next = turn(&mut e, &[1], 0);
    e.viewer.paint(1, |_| None);
    let painted = e.viewer.frame();
    assert_eq!(tile_ids(&painted, 1), tile_ids(&frame, 1));

    // Results of the first change are out of date as well.
    e.run(&plan);
    assert_eq!(tile_ids(&e.viewer.frame(), 1), tile_ids(&frame, 1));
    e.run(&next);
    let frame = e.viewer.frame();
    assert!(frame.complete);
    assert_turned(&frame, 1, 0, (0, 0));
}
