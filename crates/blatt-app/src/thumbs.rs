//! Page thumbnails: where they go, which ones to render and which to keep.
//!
//! All positions are device pixels from the top left of the list.

use std::cmp::Reverse;
use std::collections::{HashMap, HashSet};
use std::ops::Range;
use std::sync::Arc;

use blatt_render::{CancelToken, Priority, Size, TileGrid, TileRequest};
use blatt_view::{Job, Rect, Revision};

use crate::pixels::{GpuTile, Outcome};

/// Largest size of a thumbnail in logical pixels.
const BOX: (f64, f64) = (120.0, 168.0);
/// Space around a thumbnail in logical pixels.
const PADDING: f64 = 8.0;
/// Height of the label below a thumbnail in logical pixels.
const LABEL: f64 = 24.0;
/// Upper bound for the pixels of all thumbnails; about 250 at 125 % scaling.
const BUDGET: usize = 32 << 20;
/// Sets the ids of thumbnail jobs apart from those of the viewer core, which count up from 1.
const ID_BASE: u64 = 1 << 63;

/// Where a page goes in the list.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Cell {
    /// The whole cell, with label and padding.
    pub area: Rect,
    /// The page itself.
    pub image: Rect,
}

struct Thumb {
    tile: Arc<GpuTile>,
    used: u64,
    /// Whether the page looks different by now, so that this only stands in for a new one.
    is_old: bool,
}

/// The thumbnails of one document.
pub struct Thumbs {
    sizes: Vec<Size>,
    /// How often each page has changed, for those that have.
    revisions: HashMap<u32, u32>,
    scale: f64,
    width: f64,
    columns: usize,
    /// Top of each row, and the end of the last one.
    tops: Vec<f64>,
    cache: HashMap<u32, Thumb>,
    bytes: usize,
    budget: usize,
    /// Jobs for wanted pages, handed out and not finished.
    issued: HashMap<u32, Job>,
    failed: HashSet<u32>,
    visible: Range<u32>,
    clock: u64,
    next_id: u64,
}

impl Thumbs {
    /// Creates the list for pages of these sizes; it has no width yet.
    pub fn new(sizes: Vec<Size>) -> Self {
        Self::with_budget(sizes, BUDGET)
    }

    fn with_budget(sizes: Vec<Size>, budget: usize) -> Self {
        Self {
            sizes,
            revisions: HashMap::new(),
            scale: 1.0,
            width: 0.0,
            columns: 1,
            tops: vec![0.0],
            cache: HashMap::new(),
            bytes: 0,
            budget,
            issued: HashMap::new(),
            failed: HashSet::new(),
            visible: 0..0,
            clock: 0,
            next_id: ID_BASE,
        }
    }

    /// Lays the list out for a view of `width` pixels, `scale` pixels per logical pixel.
    pub fn set_view(&mut self, width: f64, scale: f64) {
        if (width, scale) == (self.width, self.scale) {
            return;
        }
        if scale != self.scale {
            self.scale = scale;
            self.cache.clear();
            self.bytes = 0;
            self.failed.clear();
            self.cancel_all();
        }
        self.width = width;
        self.place_rows();
    }

    fn place_rows(&mut self) {
        let (width, scale) = (self.width, self.scale);
        self.columns = ((width / (BOX.0 + 2.0 * PADDING) / scale) as usize).max(1);
        let around = self.px(PADDING) * 2.0 + self.px(LABEL);
        self.tops.clear();
        self.tops.push(0.0);
        let mut top = 0.0;
        for row in 0..self.sizes.len().div_ceil(self.columns) {
            let pages = row * self.columns..((row + 1) * self.columns).min(self.sizes.len());
            let tallest = pages
                .map(|page| self.pixels(page as u32).1)
                .max()
                .unwrap_or(0);
            top += f64::from(tallest) + around;
            self.tops.push(top);
        }
    }

    /// Takes in that pages look different from now on. Those in view are turned along until they
    /// have been rendered anew.
    pub fn revise(&mut self, revised: &[Revision]) {
        for revision in revised {
            let page = revision.page;
            let Some(size) = self.sizes.get_mut(page as usize) else {
                continue;
            };
            *size = revision.size;
            *self.revisions.entry(page).or_default() += 1;
            self.failed.remove(&page);
            if let Some(job) = self.issued.remove(&page) {
                job.cancel.cancel();
            }
            let Some(mut thumb) = self.cache.remove(&page) else {
                continue;
            };
            self.bytes -= thumb.tile.bytes();
            if self.visible.contains(&page) {
                let size = (thumb.tile.width, thumb.tile.height);
                thumb.tile = Arc::new(thumb.tile.turned(revision.quarter_turns, size));
                thumb.is_old = true;
                self.bytes += thumb.tile.bytes();
                self.cache.insert(page, thumb);
            }
        }
        // Rows are as tall as their tallest page.
        if self.width > 0.0 {
            self.place_rows();
        }
    }

    fn revision(&self, page: u32) -> u32 {
        self.revisions.get(&page).copied().unwrap_or_default()
    }

    /// Returns the height of the whole list.
    pub fn height(&self) -> f64 {
        self.tops.last().copied().unwrap_or(0.0)
    }

    /// Returns the number of pages next to each other.
    pub fn columns(&self) -> u32 {
        self.columns as u32
    }

    /// Returns the pages whose cells overlap `top..bottom`.
    pub fn pages_in(&self, top: f64, bottom: f64) -> Range<u32> {
        let rows = self.tops.len() - 1;
        let first = self.tops[1..].partition_point(|&end| end <= top);
        let end = self.tops[..rows].partition_point(|&start| start < bottom);
        let page = |row: usize| (row * self.columns).min(self.sizes.len()) as u32;
        page(first)..page(end.max(first))
    }

    /// Returns where a page goes, or `None` if it does not exist.
    pub fn cell(&self, page: u32) -> Option<Cell> {
        if page as usize >= self.sizes.len() {
            return None;
        }
        let (row, column) = (page as usize / self.columns, page as usize % self.columns);
        let (top, end) = (self.tops[row], self.tops[row + 1]);
        let edge = |column: usize| (self.width * column as f64 / self.columns as f64).round();
        let (left, right) = (edge(column), edge(column + 1));
        let (width, height) = self.pixels(page);
        let (width, height) = (f64::from(width), f64::from(height));
        // Labels of a row line up, so the pages stand on a common line.
        let bottom = end - self.px(PADDING) - self.px(LABEL);
        Some(Cell {
            area: Rect::new(left, top, right - left, end - top),
            image: Rect::new(
                ((left + right - width) / 2.0).floor(),
                bottom - height,
                width,
                height,
            ),
        })
    }

    /// Plans for a view of `top..bottom` and returns the jobs, most urgent first.
    ///
    /// Besides the visible thumbnails, one view above and below is prepared,
    /// as far as the budget allows.
    pub fn plan(&mut self, top: f64, bottom: f64) -> Vec<Job> {
        self.visible = self.pages_in(top, bottom);
        let margin = bottom - top;
        let around = self.pages_in(top - margin, bottom + margin);
        self.clock += 1;

        let mut wanted: Vec<u32> = self.visible.clone().collect();
        // Alternating, because the user may turn either way.
        let mut below = self.visible.end..around.end;
        let mut above = (around.start..self.visible.start).rev();
        loop {
            let pair = (below.next(), above.next());
            wanted.extend(pair.0);
            wanted.extend(pair.1);
            if pair == (None, None) {
                break;
            }
        }
        // More than fits would be evicted, wanted again and rendered without end.
        let mut bytes = 0;
        let fitting = wanted.iter().take_while(|&&page| {
            let (width, height) = self.pixels(page);
            bytes += width as usize * height as usize * 4;
            bytes <= self.budget
        });
        wanted.truncate(fitting.count().max(self.visible.len()));
        for page in &wanted {
            if let Some(thumb) = self.cache.get_mut(page) {
                thumb.used = self.clock;
            }
        }
        let keep: HashSet<u32> = wanted.iter().copied().collect();
        self.issued.retain(|page, job| {
            let keep = keep.contains(page);
            if !keep {
                job.cancel.cancel();
            }
            keep
        });

        let mut jobs = Vec::new();
        for page in wanted {
            let has_picture = self.cache.get(&page).is_some_and(|thumb| !thumb.is_old);
            if has_picture || self.failed.contains(&page) {
                continue;
            }
            if !self.issued.contains_key(&page) {
                self.next_id += 1;
                let scale = self.page_scale(page);
                let edge = TileGrid::whole_page(self.sizes[page as usize], scale).edge;
                let job = Job {
                    id: self.next_id,
                    request: TileRequest {
                        page,
                        scale,
                        edge,
                        col: 0,
                        row: 0,
                        priority: Priority::Thumbnail,
                    },
                    revision: self.revision(page),
                    // In one piece.
                    gpu_edge: edge,
                    cancel: CancelToken::new(),
                };
                self.issued.insert(page, job);
            }
            jobs.push(self.issued[&page].clone());
        }
        jobs
    }

    /// Drops all plans, because the list is hidden.
    pub fn cancel_all(&mut self) {
        for (_, job) in self.issued.drain() {
            job.cancel.cancel();
        }
        self.visible = 0..0;
    }

    /// Takes back a job's result. Returns `true` if there is a new thumbnail.
    pub fn finish(&mut self, job: &Job, outcome: Outcome) -> bool {
        let page = job.request.page;
        if self.issued.get(&page).is_some_and(|j| j.id == job.id) {
            self.issued.remove(&page);
        }
        // Rendered for another monitor, or before the page was changed.
        if self.sizes.len() <= page as usize
            || job.request.scale != self.page_scale(page)
            || job.revision != self.revision(page)
        {
            return false;
        }
        match outcome {
            Outcome::Rendered(tiles) => {
                let Some(tile) = tiles.into_iter().next() else {
                    return false;
                };
                self.bytes += tile.bytes();
                let thumb = Thumb {
                    tile,
                    used: self.clock,
                    is_old: false,
                };
                if let Some(old) = self.cache.insert(page, thumb) {
                    self.bytes -= old.tile.bytes();
                }
                self.evict();
                self.cache.contains_key(&page)
            }
            Outcome::Cancelled => false,
            Outcome::Failed(_) => {
                self.failed.insert(page);
                false
            }
        }
    }

    /// Returns the picture of a page, if it has been rendered.
    pub fn picture(&self, page: u32) -> Option<&GpuTile> {
        self.cache.get(&page).map(|t| &*t.tile)
    }

    /// Removes the thumbnails out of view for the longest time until the rest fits.
    fn evict(&mut self) {
        while self.bytes > self.budget {
            let oldest = self
                .cache
                .iter()
                .filter(|(page, _)| !self.visible.contains(page))
                .min_by_key(|(page, t)| (t.used, Reverse(self.distance(**page))))
                .map(|(&page, _)| page);
            let Some(thumb) = oldest.and_then(|page| self.cache.remove(&page)) else {
                break;
            };
            self.bytes -= thumb.tile.bytes();
        }
    }

    fn distance(&self, page: u32) -> u32 {
        page.abs_diff(self.visible.start)
    }

    fn px(&self, logical: f64) -> f64 {
        (logical * self.scale).round()
    }

    /// Returns the render scale at which a page fits its box.
    fn page_scale(&self, page: u32) -> f32 {
        let size = self.sizes[page as usize];
        let fit = |points: f32, room: f64| self.px(room) / f64::from(points.max(1.0));
        fit(size.width, BOX.0).min(fit(size.height, BOX.1)) as f32
    }

    fn pixels(&self, page: u32) -> (u32, u32) {
        let grid = TileGrid::new(self.sizes[page as usize], self.page_scale(page));
        (grid.width_px, grid.height_px)
    }
}

#[cfg(test)]
mod tests {
    use blatt_render::Tile;

    use super::*;

    const A4: Size = Size {
        width: 595.0,
        height: 842.0,
    };
    const WIDE: Size = Size {
        width: 842.0,
        height: 595.0,
    };
    /// Height of a row of A4 pages without scaling.
    const ROW: f64 = 168.0 + 24.0 + 16.0;

    fn thumbs(pages: usize, width: f64) -> Thumbs {
        let mut t = Thumbs::new(vec![A4; pages]);
        t.set_view(width, 1.0);
        t
    }

    fn render(job: &Job) -> Outcome {
        let r = job.request;
        let grid = TileGrid::with_edge(A4, r.scale, r.edge);
        assert_eq!(grid.count(), 1);
        job.cut(&Tile {
            page: r.page,
            scale: r.scale,
            edge: r.edge,
            col: 0,
            row: 0,
            width: grid.width_px,
            height: grid.height_px,
            rgba: vec![255; (grid.width_px * grid.height_px * 4) as usize],
        })
    }

    fn pages(jobs: &[Job]) -> Vec<u32> {
        jobs.iter().map(|j| j.request.page).collect()
    }

    #[test]
    fn pages_fit_their_box_at_every_scaling() {
        for scale in [1.0, 1.25, 1.5, 2.0] {
            let odd = Size {
                width: 3.0,
                height: 14400.0,
            };
            let mut t = Thumbs::new(vec![A4, WIDE, odd]);
            t.set_view(200.0 * scale, scale);
            for page in 0..3 {
                let c = t.cell(page).unwrap();
                assert!(c.image.width <= t.px(BOX.0) && c.image.height <= t.px(BOX.1));
                assert!(c.image.width >= 1.0 && c.image.height >= 1.0);
                assert_eq!(c.area.intersection(&c.image), Some(c.image));
                assert_eq!(c.image.x.fract() + c.image.y.fract(), 0.0);
            }
        }
    }

    #[test]
    fn wide_views_get_more_columns() {
        assert_eq!(thumbs(9, 100.0).columns(), 1);
        assert_eq!(thumbs(9, 271.0).columns(), 1);
        let t = thumbs(9, 272.0);
        assert_eq!(t.columns(), 2);
        assert_eq!(t.height(), 5.0 * ROW);
        assert_eq!(t.cell(3).unwrap().area, Rect::new(136.0, ROW, 136.0, ROW));
        assert_eq!(t.cell(9), None);
    }

    #[test]
    fn rows_are_as_tall_as_their_tallest_page() {
        let mut t = Thumbs::new(vec![WIDE, A4, WIDE]);
        t.set_view(272.0, 1.0);
        let labels: Vec<f64> = (0..2).map(|p| t.cell(p).unwrap().image.bottom()).collect();
        assert_eq!(labels[0], labels[1]);
        assert!(t.cell(2).unwrap().area.height < ROW);
    }

    #[test]
    fn finds_the_pages_in_view() {
        let t = thumbs(10, 150.0);
        assert_eq!(t.pages_in(0.0, ROW), 0..1);
        assert_eq!(t.pages_in(ROW - 1.0, ROW + 1.0), 0..2);
        assert_eq!(t.pages_in(-500.0, 1e9), 0..10);
        assert_eq!(t.pages_in(1e9, 2e9), 10..10);
        assert_eq!(thumbs(0, 150.0).pages_in(0.0, 100.0), 0..0);
        // The last row of two columns is not full.
        assert_eq!(thumbs(3, 280.0).pages_in(0.0, 1e9), 0..3);
    }

    #[test]
    fn visible_pages_come_first_and_then_their_neighbors() {
        let mut t = thumbs(100, 150.0);
        let jobs = t.plan(10.0 * ROW, 12.0 * ROW);
        assert_eq!(pages(&jobs), [10, 11, 12, 9, 13, 8]);
        assert!(jobs.iter().all(|j| j.id > ID_BASE));
    }

    #[test]
    fn a_job_keeps_its_id_while_wanted() {
        let mut t = thumbs(100, 150.0);
        let before = t.plan(0.0, ROW);
        let after = t.plan(ROW, 2.0 * ROW);
        assert_eq!(pages(&after), [1, 2, 0]);
        assert_eq!(after[0].id, before[1].id);
        t.plan(50.0 * ROW, 51.0 * ROW);
        assert!(before.iter().all(|j| j.cancel.is_cancelled()));
    }

    #[test]
    fn finished_pages_are_not_rendered_again() {
        let mut t = thumbs(100, 150.0);
        let jobs = t.plan(0.0, ROW);
        assert!(t.finish(&jobs[0], render(&jobs[0])));
        assert!(!t.finish(&jobs[1], Outcome::Failed("broken".into())));
        assert!(t.plan(0.0, ROW).is_empty());
        assert_eq!(
            t.picture(0).unwrap().width,
            t.cell(0).unwrap().image.width as u32
        );
    }

    #[test]
    fn memory_stays_within_the_budget() {
        let one = 119 * 168 * 4;
        let mut t = Thumbs::with_budget(vec![A4; 1000], 10 * one);
        t.set_view(150.0, 1.0);
        for row in 0..200 {
            let top = f64::from(row) * ROW;
            for job in t.plan(top, top + 2.0 * ROW) {
                t.finish(&job, render(&job));
            }
            assert!(t.bytes <= 10 * one, "{} bytes", t.bytes);
            assert_eq!(t.bytes, t.cache.values().map(|c| c.tile.bytes()).sum());
            assert!(t.picture(row).is_some() && t.picture(row + 1).is_some());
        }
    }

    #[test]
    fn visible_pages_survive_a_budget_that_is_too_small() {
        let mut t = Thumbs::with_budget(vec![A4; 10], 1);
        t.set_view(150.0, 1.0);
        for job in t.plan(0.0, 2.0 * ROW) {
            t.finish(&job, render(&job));
        }
        assert!(t.picture(0).is_some() && t.picture(1).is_some());
        assert_eq!(t.cache.len(), 2);
    }

    #[test]
    fn rendering_ends_when_the_neighbors_exceed_the_budget() {
        let one = 119 * 168 * 4;
        let mut t = Thumbs::with_budget(vec![A4; 100], 4 * one);
        t.set_view(150.0, 1.0);
        let plan = |t: &mut Thumbs| t.plan(10.0 * ROW, 12.0 * ROW);
        assert_eq!(pages(&plan(&mut t)), [10, 11, 12, 9]);
        for _ in 0..4 {
            let job = plan(&mut t).remove(0);
            t.finish(&job, render(&job));
        }
        assert!(plan(&mut t).is_empty());
    }

    #[test]
    fn a_turned_page_keeps_its_picture_until_there_is_a_new_one() {
        let mut t = thumbs(100, 150.0);
        let before = t.plan(0.0, ROW + 1.0);
        assert_eq!(pages(&before), [0, 1, 2]);
        t.finish(&before[0], render(&before[0]));
        t.finish(&before[2], render(&before[2]));
        let old = t.picture(0).unwrap().id;
        let turn = |page| Revision {
            page,
            size: WIDE,
            quarter_turns: 1,
        };
        t.revise(&[turn(0), turn(1), turn(2), turn(500)]);
        assert!(before[1].cancel.is_cancelled());

        // The rows are lower now, and the picture has the shape of its place.
        assert!(t.cell(1).unwrap().area.y < ROW);
        let (picture, cell) = (t.picture(0).unwrap(), t.cell(0).unwrap());
        assert_ne!(picture.id, old);
        let shape = |width: f64, height: f64| (width / height * 20.0).round();
        assert_eq!(
            shape(picture.width.into(), picture.height.into()),
            shape(cell.image.width, cell.image.height)
        );
        // What is out of view has to wait.
        assert!(t.picture(2).is_none());

        // The page still has to be rendered, and a result from before does not count.
        let again = t.plan(0.0, ROW);
        assert_eq!(pages(&again)[..2], [0, 1]);
        assert!(!t.finish(&before[1], render(&before[1])));
        assert!(t.finish(&again[0], render(&again[0])));
        assert!(!pages(&t.plan(0.0, ROW)).contains(&0));
        assert_eq!(t.bytes, t.cache.values().map(|c| c.tile.bytes()).sum());
    }

    #[test]
    fn another_monitor_needs_other_pictures() {
        let mut t = thumbs(3, 150.0);
        let jobs = t.plan(0.0, ROW);
        t.finish(&jobs[0], render(&jobs[0]));
        t.set_view(300.0, 2.0);
        assert!(t.picture(0).is_none());
        assert!(!t.finish(&jobs[1], render(&jobs[1])), "too late");
        assert_eq!(t.bytes, 0);
    }
}
