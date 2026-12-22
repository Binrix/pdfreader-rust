//! Spreads new tiles over several frames.
//!
//! Sharp tiles tend to arrive in bursts, and uploading a burst to the GPU takes
//! several frames' time. The viewer core shows stand-ins until it learns of a
//! tile, so handing results over bit by bit costs nothing but a moment of blur.

use std::collections::VecDeque;

use blatt_render::Priority;
use blatt_view::Job;

use crate::pixels::Outcome;

/// Pixels of new visible tiles per frame: one full render tile of the viewer core.
pub const PIXELS_PER_FRAME: u64 = 1024 * 1024;

/// Finished jobs the viewer core has not been told about yet.
#[derive(Default)]
pub struct Backlog(VecDeque<(Job, Outcome)>);

impl Backlog {
    /// Adds a finished job.
    pub fn push(&mut self, job: Job, outcome: Outcome) {
        self.0.push_back((job, outcome));
    }

    /// Takes the next job, spending its share of `budget`; `None` ends the frame's turn.
    ///
    /// A job larger than a whole budget still passes once something is left of it,
    /// so every frame makes progress.
    pub fn pop(&mut self, budget: &mut u64) -> Option<(Job, Outcome)> {
        let (job, outcome) = self.0.front()?;
        let cost = upload(job, outcome);
        if cost > 0 && *budget == 0 {
            return None;
        }
        *budget = budget.saturating_sub(cost);
        self.0.pop_front()
    }

    /// Returns whether nothing is waiting.
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// Forgets everything that is waiting.
    pub fn clear(&mut self) {
        self.0.clear();
    }
}

/// Returns how many pixels go to the GPU at once because of a result.
fn upload(job: &Job, outcome: &Outcome) -> u64 {
    match outcome {
        // Tiles off screen stay in main memory until they are scrolled to.
        Outcome::Rendered(tiles)
            if job.request.priority == Priority::Visible && !job.cancel.is_cancelled() =>
        {
            tiles
                .iter()
                .map(|t| u64::from(t.width) * u64::from(t.height))
                .sum()
        }
        _ => 0,
    }
}

#[cfg(test)]
mod tests {
    use blatt_render::{CancelToken, Tile, TileRequest};

    use super::*;

    fn job(id: u64, priority: Priority) -> Job {
        Job {
            id,
            request: TileRequest {
                page: 0,
                scale: 1.0,
                edge: 10,
                col: 0,
                row: 0,
                priority,
            },
            gpu_edge: 5,
            cancel: CancelToken::default(),
        }
    }

    fn rendered() -> Outcome {
        job(0, Priority::Visible).cut(&Tile {
            page: 0,
            scale: 1.0,
            edge: 10,
            col: 0,
            row: 0,
            width: 10,
            height: 10,
            rgba: vec![0; 400],
        })
    }

    fn turn(backlog: &mut Backlog, mut budget: u64) -> Vec<u64> {
        std::iter::from_fn(|| backlog.pop(&mut budget))
            .map(|(job, _)| job.id)
            .collect()
    }

    #[test]
    fn visible_tiles_are_spread_over_frames() {
        let mut backlog = Backlog::default();
        for id in 0..3 {
            backlog.push(job(id, Priority::Visible), rendered());
        }
        assert_eq!(turn(&mut backlog, 100), [0]);
        assert_eq!(turn(&mut backlog, 200), [1, 2]);
        assert!(backlog.is_empty());
    }

    #[test]
    fn what_needs_no_upload_passes_freely() {
        let mut backlog = Backlog::default();
        let cancelled = job(3, Priority::Visible);
        cancelled.cancel.cancel();
        backlog.push(job(0, Priority::Visible), rendered());
        backlog.push(job(1, Priority::Neighbor), rendered());
        backlog.push(job(2, Priority::Visible), Outcome::Cancelled);
        backlog.push(cancelled, rendered());
        backlog.push(job(4, Priority::Visible), rendered());
        assert_eq!(turn(&mut backlog, 100), [0, 1, 2, 3]);
        assert_eq!(turn(&mut backlog, 100), [4]);
    }

    #[test]
    fn a_tile_larger_than_the_budget_passes() {
        let mut backlog = Backlog::default();
        backlog.push(job(0, Priority::Visible), rendered());
        assert_eq!(turn(&mut backlog, 1), [0]);
    }
}
