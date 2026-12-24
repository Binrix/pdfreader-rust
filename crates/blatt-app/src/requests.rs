//! Requests to a background thread that may change before it gets to them.
//!
//! What is in view changes with every frame while the user scrolls. So a new list of requests
//! replaces the last one instead of joining the end of a queue.

use std::sync::{Condvar, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

/// What the UI thread wants from background threads, most urgent first.
pub struct Requests<T> {
    state: Mutex<State<T>>,
    changed: Condvar,
}

struct State<T> {
    /// The next one last.
    wanted: Vec<T>,
    /// What is being worked on or on its way to the UI thread.
    under_way: Vec<T>,
    is_closed: bool,
}

impl<T> Default for Requests<T> {
    fn default() -> Self {
        let state = State {
            wanted: Vec::new(),
            under_way: Vec::new(),
            is_closed: false,
        };
        Self {
            state: Mutex::new(state),
            changed: Condvar::new(),
        }
    }
}

impl<T> Requests<T> {
    fn lock(&self) -> MutexGuard<'_, State<T>> {
        // No code that can panic runs while the lock is held.
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Ends all threads that wait for a request, now or later.
    pub fn close(&self) {
        self.lock().is_closed = true;
        self.changed.notify_all();
    }
}

impl<T: Clone + PartialEq> Requests<T> {
    /// Asks for `wanted`, the most urgent first, instead of what was asked for before.
    ///
    /// What is under way already is not asked for again.
    pub fn replace(&self, wanted: &[T]) {
        let mut state = self.lock();
        let State {
            wanted: old,
            under_way,
            ..
        } = &mut *state;
        let new = wanted.iter().rev().filter(|new| !under_way.contains(new));
        old.clear();
        old.extend(new.cloned());
        if !old.is_empty() {
            self.changed.notify_all();
        }
    }

    /// Notes that the UI thread has got the answer to a request, which can be made again.
    pub fn arrived(&self, is_meant: impl Fn(&T) -> bool) {
        self.lock().under_way.retain(|request| !is_meant(request));
    }

    /// Waits for the next request; `None` after `patience`, or once nobody wants any more.
    pub fn next(&self, patience: Option<Duration>) -> Option<T> {
        let mut state = self.lock();
        loop {
            if state.is_closed {
                return None;
            }
            if let Some(next) = state.wanted.pop() {
                state.under_way.push(next.clone());
                return Some(next);
            }
            state = match patience {
                None => self
                    .changed
                    .wait(state)
                    .unwrap_or_else(PoisonError::into_inner),
                Some(time) => {
                    let waited = self.changed.wait_timeout(state, time);
                    let (state, timeout) = waited.unwrap_or_else(PoisonError::into_inner);
                    if timeout.timed_out() && state.wanted.is_empty() {
                        return None;
                    }
                    state
                }
            };
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn something_is_done_once_until_it_has_arrived() {
        let requests = Requests::default();
        let taken = || requests.next(Some(Duration::ZERO));
        requests.replace(&[4, 5]);
        assert_eq!(taken(), Some(4));
        // The view asks again with every frame.
        requests.replace(&[4, 5]);
        requests.replace(&[4, 6]);
        assert_eq!((taken(), taken()), (Some(6), None));
        requests.arrived(|&request| request == 4);
        requests.replace(&[4, 6]);
        assert_eq!((taken(), taken()), (Some(4), None));
    }

    #[test]
    fn nothing_is_handed_out_after_closing() {
        let requests = Requests::default();
        requests.replace(&[1]);
        requests.close();
        assert_eq!(requests.next(None), None);
    }
}
