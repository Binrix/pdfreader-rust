//! Hand-over of jobs to render threads.
//!
//! The viewer itself owns no threads. This queue is the small piece of
//! shared state between the GUI thread, which replaces the pending jobs after
//! every [`Plan`](crate::Plan), and the workers, which take them in order.

use std::collections::{HashSet, VecDeque};
use std::sync::{Condvar, Mutex, MutexGuard, PoisonError};

use blatt_render::Renderer;

use crate::viewer::{Job, Outcome};

/// Pending and running jobs, shared between the GUI and render threads.
#[derive(Debug, Default)]
pub struct JobQueue {
    state: Mutex<State>,
    ready: Condvar,
}

#[derive(Debug, Default)]
struct State {
    pending: VecDeque<Job>,
    /// Ids of jobs taken by a worker and not yet [`complete`](JobQueue::complete)d.
    running: HashSet<u64>,
    closed: bool,
}

impl JobQueue {
    /// Creates an empty, open queue.
    pub fn new() -> Self {
        Self::default()
    }

    /// Replaces the pending jobs with `jobs`, skipping those already running.
    pub fn replace(&self, jobs: Vec<Job>) {
        let mut s = self.lock();
        let running = &s.running;
        let pending = jobs
            .into_iter()
            .filter(|j| !running.contains(&j.id))
            .collect();
        s.pending = pending;
        drop(s);
        self.ready.notify_all();
    }

    /// Takes the most urgent job, waiting until there is one.
    ///
    /// Returns `None` once the queue is closed. Jobs cancelled while pending
    /// are skipped.
    pub fn pop(&self) -> Option<Job> {
        let mut s = self.lock();
        loop {
            if s.closed {
                return None;
            }
            if let Some(job) = Self::take(&mut s) {
                return Some(job);
            }
            s = self.ready.wait(s).unwrap_or_else(PoisonError::into_inner);
        }
    }

    /// Takes the most urgent job without waiting.
    pub fn try_pop(&self) -> Option<Job> {
        let mut s = self.lock();
        if s.closed {
            return None;
        }
        Self::take(&mut s)
    }

    /// Marks a job as done.
    ///
    /// Call this on the GUI thread after [`Viewer::finish`](crate::Viewer::finish):
    /// until then the viewer still lists the job, and the queue must keep
    /// treating it as running so it is not rendered twice.
    pub fn complete(&self, job: &Job) {
        self.lock().running.remove(&job.id);
    }

    /// Wakes all workers and makes [`pop`](Self::pop) return `None` from now on.
    pub fn close(&self) {
        self.lock().closed = true;
        self.ready.notify_all();
    }

    /// Returns the number of pending jobs.
    pub fn pending(&self) -> usize {
        self.lock().pending.len()
    }

    /// Returns the number of jobs taken and not yet completed.
    pub fn running(&self) -> usize {
        self.lock().running.len()
    }

    fn take(s: &mut State) -> Option<Job> {
        while let Some(job) = s.pending.pop_front() {
            if !job.cancel.is_cancelled() {
                s.running.insert(job.id);
                return Some(job);
            }
        }
        None
    }

    fn lock(&self) -> MutexGuard<'_, State> {
        // Every update leaves the state consistent, so a panic elsewhere cannot corrupt it.
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// Renders jobs from `queue` on the calling thread until the queue is closed
/// or `deliver` returns `false`.
///
/// `deliver` should pass the job and its outcome to the GUI thread, which
/// calls [`Viewer::finish`](crate::Viewer::finish) and then
/// [`JobQueue::complete`].
pub fn run_worker<R: Renderer>(
    renderer: &R,
    doc: &R::Doc,
    queue: &JobQueue,
    mut deliver: impl FnMut(Job, Outcome) -> bool,
) {
    while let Some(job) = queue.pop() {
        let outcome = match renderer.render_tile(doc, &job.request, &job.cancel) {
            Ok(Some(tile)) => Outcome::Rendered(tile),
            Ok(None) => Outcome::Cancelled,
            Err(e) => Outcome::Failed(e.to_string()),
        };
        if !deliver(job, outcome) {
            break;
        }
    }
}

#[cfg(test)]
mod tests {
    use blatt_render::{CancelToken, Priority, TileRequest};

    use super::*;

    fn job(id: u64) -> Job {
        Job {
            id,
            request: TileRequest {
                page: 0,
                scale: 1.0,
                edge: 64,
                col: id as u32,
                row: 0,
                priority: Priority::Visible,
            },
            cancel: CancelToken::new(),
        }
    }

    #[test]
    fn replace_skips_running_jobs() {
        let q = JobQueue::new();
        q.replace(vec![job(1), job(2)]);
        assert_eq!(q.try_pop().map(|j| j.id), Some(1));
        q.replace(vec![job(1), job(2), job(3)]);
        assert_eq!(q.pending(), 2);
        assert_eq!(q.try_pop().map(|j| j.id), Some(2));
        q.complete(&job(1));
        assert_eq!(q.running(), 1);
    }

    #[test]
    fn cancelled_jobs_are_skipped() {
        let q = JobQueue::new();
        let a = job(1);
        q.replace(vec![a.clone(), job(2)]);
        a.cancel.cancel();
        assert_eq!(q.try_pop().map(|j| j.id), Some(2));
        assert!(q.try_pop().is_none());
    }

    #[test]
    fn close_releases_waiting_workers() {
        let q = JobQueue::new();
        std::thread::scope(|s| {
            let worker = s.spawn(|| q.pop());
            q.close();
            assert!(worker.join().unwrap().is_none());
        });
    }
}
