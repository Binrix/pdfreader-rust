//! Viewer behaviour against a fake renderer.
//!
//! Except for the worker test, jobs run synchronously in plan order, so every
//! test is deterministic.

use std::fmt;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc;
use std::time::Duration;

use blatt_render::{CancelToken, Priority, Renderer, Size, Tile, TileGrid, TileRequest};
use blatt_view::{Config, Frame, Job, JobQueue, Outcome, Plan, Point, Rect, Viewer, run_worker};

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

    fn open(&self, _data: std::sync::Arc<[u8]>) -> Result<Vec<Size>, FakeError> {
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
        prefetch: 1.0,
        budget: usize::MAX,
    }
}

struct Env {
    fake: Fake,
    doc: Vec<Size>,
    viewer: Viewer,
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

    fn render(&self, job: &Job) -> Outcome {
        match self.fake.render_tile(&self.doc, &job.request, &job.cancel) {
            Ok(Some(tile)) => Outcome::Rendered(tile),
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
fn page_area(frame: &Frame, vp: Rect) -> f64 {
    frame
        .pages
        .iter()
        .map(|p| area(p.rect.intersection(&vp)))
        .sum()
}

/// Area of the viewport covered by tiles; tiles of one scale never overlap.
fn tile_area(frame: &Frame, vp: Rect, scale: Option<f32>) -> f64 {
    frame
        .tiles
        .iter()
        .filter(|d| scale.is_none_or(|s| d.tile.scale == s))
        .map(|d| area(d.dst.intersection(&vp)))
        .sum()
}

#[test]
fn renders_at_device_resolution() {
    let mut e = Env::new(3, Config::default());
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

#[test]
fn finer_stand_ins_are_drawn_on_top() {
    let mut e = Env::new(2, config());
    for (zoom, vp) in [
        (0.5, Rect::new(0.0, 0.0, 200.0, 400.0)),
        (2.0, Rect::new(0.0, 0.0, 300.0, 400.0)),
    ] {
        e.viewer.set_zoom(zoom, Point::default());
        let plan = e.viewer.set_viewport(vp);
        e.run(&plan);
    }
    e.viewer.set_zoom(1.0, Point::default());
    let vp = Rect::new(0.0, 0.0, 120.0, 160.0);
    let plan = e.viewer.set_viewport(vp);
    assert!(!plan.jobs.is_empty());

    let frame = e.viewer.frame();
    let scales: Vec<f32> = frame.tiles.iter().map(|d| d.tile.scale).collect();
    let coarse = scales.iter().filter(|&&s| s == 0.5).count();
    assert!(coarse > 0 && coarse < scales.len());
    assert!(scales[..coarse].iter().all(|&s| s == 0.5));
    assert!(scales[coarse..].iter().all(|&s| s == 2.0));
    assert_eq!(tile_area(&frame, vp, Some(2.0)), page_area(&frame, vp));
}

#[test]
fn budget_bounds_the_cache_while_scrolling() {
    let budget = 200_000;
    let mut e = Env::new(30, Config { budget, ..config() });
    for step in 0..60 {
        let vp = Rect::new(0.0, f64::from(step) * 70.0, 120.0, 100.0);
        let plan = e.viewer.set_viewport(vp);
        e.run(&plan);
        let frame = e.viewer.frame();
        assert!(frame.complete, "step {step}");
        assert_eq!(tile_area(&frame, vp, None), page_area(&frame, vp));
        assert!(e.viewer.cache_bytes() <= budget, "step {step}");
    }
    let evicted = e.viewer.drain_evicted();
    assert!(!evicted.is_empty());
    let mut unique = evicted.clone();
    unique.sort();
    unique.dedup();
    assert_eq!(unique.len(), evicted.len());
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
    let mut e = Env::with_pages(vec![page], Config::default());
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
    assert_eq!(&corner.tile.rgba[..4], &pixel(0, 512, 256));
    assert_eq!(
        &corner.tile.rgba[corner.tile.rgba.len() - 4..],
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
    assert!(frame.tiles.iter().all(|d| d.tile.page != 1));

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
        assert!(!e.viewer.finish(job, Outcome::Rendered(tile)));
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

#[test]
fn workers_render_until_the_view_is_complete() {
    let fake = Fake::default();
    let doc = vec![PAGE; 20];
    let queue = JobQueue::new();
    let mut viewer = Viewer::new(doc.clone(), config());
    let (tx, rx) = mpsc::channel::<(Job, Outcome)>();

    std::thread::scope(|s| {
        for _ in 0..2 {
            let tx = tx.clone();
            let (fake, doc, queue) = (&fake, &doc, &queue);
            s.spawn(move || run_worker(fake, doc, queue, |job, out| tx.send((job, out)).is_ok()));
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
