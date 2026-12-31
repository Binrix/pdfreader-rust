//! Spreads new tiles over several frames.
//!
//! Sharp tiles tend to arrive in bursts, and uploading a burst to the GPU can
//! take longer than a frame. The viewer core shows stand-ins until it learns of
//! a tile, so handing results over bit by bit costs nothing but a moment of blur.

use std::collections::VecDeque;

use blatt_view::Job;

use crate::pixels::Outcome;

/// Pixels of new visible tiles per frame: two full render tiles of the viewer core.
///
/// With one, the view gets sharp a frame later; more than two make single
/// frames longer without sharpening the view any sooner.
pub const PIXELS_PER_FRAME: u64 = 2 * 1024 * 1024;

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
    /// Only tiles that `is_awaited` says are in view cost something. One larger
    /// than a whole budget still passes once something is left of it, so every
    /// frame makes progress.
    pub fn pop(
        &mut self,
        budget: &mut u64,
        is_awaited: impl Fn(&Job) -> bool,
    ) -> Option<(Job, Outcome)> {
        let (job, outcome) = self.0.front()?;
        let cost = match outcome {
            // Tiles off screen stay in main memory until they are scrolled to.
            Outcome::Rendered(tiles) if is_awaited(job) => tiles
                .iter()
                .map(|t| u64::from(t.width) * u64::from(t.height))
                .sum(),
            _ => 0,
        };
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

#[cfg(test)]
mod tests {
    use blatt_render::{CancelToken, Priority, Tile, TileRequest};

    use super::*;

    fn job(id: u64) -> Job {
        Job {
            id,
            request: TileRequest {
                page: 0,
                scale: 1.0,
                edge: 10,
                col: 0,
                row: 0,
                // Ahead of time, whatever is in view by now.
                priority: Priority::Neighbor,
            },
            revision: 0,
            gpu_edge: 5,
            cancel: CancelToken::default(),
        }
    }

    /// Returns 100 pixels in four pieces.
    fn rendered(job: &Job) -> Outcome {
        job.cut(&Tile {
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

    fn backlog(jobs: u64) -> Backlog {
        let mut backlog = Backlog::default();
        for job in (0..jobs).map(job) {
            let outcome = rendered(&job);
            backlog.push(job, outcome);
        }
        backlog
    }

    fn turn(backlog: &mut Backlog, mut budget: u64, awaited: &[u64]) -> Vec<u64> {
        std::iter::from_fn(|| backlog.pop(&mut budget, |job| awaited.contains(&job.id)))
            .map(|(job, _)| job.id)
            .collect()
    }

    #[test]
    fn awaited_tiles_are_spread_over_frames() {
        let mut backlog = backlog(3);
        let all = [0, 1, 2];
        assert_eq!(turn(&mut backlog, 100, &all), [0]);
        assert_eq!(turn(&mut backlog, 200, &all), [1, 2]);
        assert!(backlog.is_empty());
    }

    #[test]
    fn what_needs_no_upload_passes_freely() {
        let mut backlog = backlog(2);
        backlog.push(job(2), Outcome::Cancelled);
        backlog.push(job(3), Outcome::Failed(String::new()));
        let last = job(4);
        let outcome = rendered(&last);
        backlog.push(last, outcome);
        let awaited = [0, 2, 3, 4];
        assert_eq!(turn(&mut backlog, 100, &awaited), [0, 1, 2, 3]);
        assert_eq!(turn(&mut backlog, 100, &awaited), [4]);
    }

    #[test]
    fn a_tile_that_came_into_view_while_waiting_counts() {
        let mut backlog = backlog(4);
        assert_eq!(turn(&mut backlog, 100, &[0, 2]), [0, 1]);
        // The user has scrolled on: tile 2 has left the view, tile 3 has entered it.
        assert_eq!(turn(&mut backlog, 0, &[3]), [2]);
        assert_eq!(turn(&mut backlog, 100, &[3]), [3]);
    }

    #[test]
    fn a_tile_larger_than_the_budget_passes() {
        assert_eq!(turn(&mut backlog(1), 1, &[0]), [0]);
    }
}
