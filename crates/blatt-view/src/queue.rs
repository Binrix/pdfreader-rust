//! Hand-over of jobs to render threads.
//!
//! The viewer itself owns no threads. This queue is the small piece of
//! shared state between the GUI thread, which replaces the pending jobs after
//! every [`Plan`](crate::Plan), and the workers, which take them in order.

use std::collections::{HashMap, VecDeque};
use std::sync::{Condvar, Mutex, MutexGuard, PoisonError};

use blatt_render::{Priority, Renderer};

use crate::gpu::PixelBuffer;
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
    /// Jobs for idle workers, see [`replace_spare`](JobQueue::replace_spare).
    spare: VecDeque<Job>,
    /// Id of the spare job a worker has taken, until it is completed.
    running_spare: Option<u64>,
    /// Ids and pages of jobs taken by a worker and not yet
    /// [`complete`](JobQueue::complete)d.
    running: HashMap<u64, u32>,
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
            .filter(|j| !running.contains_key(&j.id))
            .collect();
        s.pending = pending;
        drop(s);
        self.ready.notify_all();
    }

    /// Replaces the spare jobs with `jobs`, skipping the one already running.
    ///
    /// Spare jobs, such as thumbnails, start only while nothing else is
    /// pending, and only one runs at a time: a running job cannot be stopped,
    /// so the other workers stay free for whatever becomes visible next. Their
    /// ids must differ from those of all other jobs.
    pub fn replace_spare(&self, jobs: Vec<Job>) {
        let mut s = self.lock();
        let running = s.running_spare;
        s.spare = jobs.into_iter().filter(|j| Some(j.id) != running).collect();
        drop(s);
        self.ready.notify_one();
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
        let mut s = self.lock();
        s.running.remove(&job.id);
        if s.running_spare == Some(job.id) {
            s.running_spare = None;
            drop(s);
            // The next spare job was waiting for this one.
            self.ready.notify_one();
        }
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
        s.pending.retain(|j| !j.cancel.is_cancelled());
        if let Some(job) = s.pending.remove(Self::next(s)) {
            s.running.insert(job.id, job.request.page);
            return Some(job);
        }
        while s.running_spare.is_none()
            && let Some(job) = s.spare.pop_front()
        {
            if !job.cancel.is_cancelled() {
                s.running_spare = Some(job.id);
                return Some(job);
            }
        }
        None
    }

    /// Returns the position of the pending job to take next.
    ///
    /// That is the first one, unless there is something in view on a page that no
    /// worker is busy with. Workers on the same page may have to wait for each
    /// other, because the renderer decodes a large image only once.
    fn next(s: &State) -> usize {
        let visible = |j: &&Job| j.request.priority == Priority::Visible;
        s.pending
            .iter()
            .take_while(visible)
            .position(|j| !s.running.values().any(|&page| page == j.request.page))
            .unwrap_or(0)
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
pub fn run_worker<R: Renderer, P: PixelBuffer>(
    renderer: &R,
    doc: &R::Doc,
    queue: &JobQueue,
    mut deliver: impl FnMut(Job, Outcome<P>) -> bool,
) {
    while let Some(job) = queue.pop() {
        let outcome = match renderer.render_tile(doc, &job.request, &job.cancel) {
            Ok(Some(tile)) => job.cut(&tile),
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
            gpu_edge: 16,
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
    fn workers_spread_over_the_pages_in_view() {
        let on = |id, page, priority| {
            let mut job = job(id);
            job.request.page = page;
            job.request.priority = priority;
            job
        };
        let q = JobQueue::new();
        q.replace(vec![
            on(1, 4, Priority::Visible),
            on(2, 4, Priority::Visible),
            on(3, 5, Priority::Visible),
            on(4, 4, Priority::Visible),
            on(5, 4, Priority::Neighbor),
            on(6, 6, Priority::Neighbor),
        ]);
        let next = || q.try_pop().map(|j| j.id);
        assert_eq!(next(), Some(1));
        assert_eq!(next(), Some(3), "nobody is on page 5 yet");
        assert_eq!(next(), Some(2));
        q.complete(&on(1, 4, Priority::Visible));
        q.complete(&on(2, 4, Priority::Visible));
        assert_eq!(next(), Some(4));
        assert_eq!(next(), Some(5), "tiles prepared ahead keep their order");
        assert_eq!(next(), Some(6));
        assert_eq!(next(), None);
    }

    #[test]
    fn spare_jobs_wait_for_everything_else() {
        let q = JobQueue::new();
        q.replace_spare(vec![job(101), job(102)]);
        q.replace(vec![job(1)]);
        let next = || q.try_pop().map(|j| j.id);
        assert_eq!(next(), Some(1));
        assert_eq!(next(), Some(101));
        assert_eq!(next(), None, "one at a time");
        q.replace_spare(vec![job(101), job(102)]);
        q.replace(vec![job(2)]);
        q.complete(&job(101));
        assert_eq!(next(), Some(2));
        assert_eq!(next(), Some(102));
        q.complete(&job(102));
        assert_eq!(next(), None);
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
