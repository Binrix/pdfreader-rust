use std::collections::VecDeque;

/// What an edit leaves behind in the saved change log.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Change {
    /// Namespaced identifier such as `core.page.rotate`.
    pub op: String,
    /// Human-readable description, shown even when the contributing plugin is not installed.
    pub label: String,
    /// `true` if an already saved change was taken back.
    pub reverted: bool,
}

impl Change {
    /// Creates a non-reverted change.
    pub fn new(op: impl Into<String>, label: impl Into<String>) -> Self {
        Self {
            op: op.into(),
            label: label.into(),
            reverted: false,
        }
    }

    fn inverted(&self) -> Self {
        Self {
            reverted: !self.reverted,
            ..self.clone()
        }
    }
}

/// A reversible edit of state `S`.
pub trait Command<S>: Send {
    /// Returns a short, user-facing name for menus.
    fn label(&self) -> &str;

    /// Applies the edit and returns `false` if it had no effect.
    ///
    /// A command that returns `false` must leave `state` unchanged.
    fn apply(&mut self, state: &mut S) -> bool;

    /// Reverts an edit that was previously applied successfully.
    fn revert(&mut self, state: &mut S);

    /// Returns the change-log record for this edit as it was applied.
    fn record(&self) -> Change;
}

struct Done<S> {
    id: u64,
    cmd: Box<dyn Command<S>>,
}

/// The state of a [`History`] at one moment, to tell later that it has been saved.
#[derive(Debug, Clone)]
pub struct Moment {
    /// The commands that could be undone.
    applied: Vec<(u64, Change)>,
    /// No command from later on has a number up to this one.
    last: u64,
}

/// A state together with everything that has led to it, for undo and redo.
///
/// The state only changes through commands, so nothing gets past the history. It knows the
/// *net* changes since the last save: an edit that was undone and redone does not appear, and
/// undoing an already saved edit appears as a reverted change.
///
/// # Examples
///
/// ```
/// use blatt_doc::{History, Pages, RotatePages, Rotation};
///
/// let mut history = History::new(Pages::from_count(3));
/// history.execute(Box::new(RotatePages::new([0, 2], Rotation::R90)));
/// assert_eq!(history.state().get(2).unwrap().rotation, Rotation::R90);
/// assert!(history.is_dirty());
///
/// history.mark_saved();
/// history.undo();
/// assert!(history.pending_changes()[0].reverted);
/// ```
pub struct History<S> {
    state: S,
    undo: VecDeque<Done<S>>,
    redo: Vec<Done<S>>,
    saved: Vec<(u64, Change)>,
    // Commands executed since the last save that no longer fit into `undo`.
    // They can't be undone any more but still belong into the next log entry.
    evicted: Vec<(u64, Change)>,
    /// The highest number of a command that no longer fits, saved or not; 0 if all still do.
    last_evicted: u64,
    next_id: u64,
    limit: usize,
}

impl<S> History<S> {
    /// Number of undo steps kept by [`History::new`].
    pub const DEFAULT_LIMIT: usize = 1000;

    /// Starts with `state`, which counts as saved, and [`DEFAULT_LIMIT`](Self::DEFAULT_LIMIT)
    /// undo steps.
    pub fn new(state: S) -> Self {
        Self::with_limit(state, Self::DEFAULT_LIMIT)
    }

    /// Starts with `state` and keeps at most `limit` undo steps (at least one).
    pub fn with_limit(state: S, limit: usize) -> Self {
        Self {
            state,
            undo: VecDeque::new(),
            redo: Vec::new(),
            saved: Vec::new(),
            evicted: Vec::new(),
            last_evicted: 0,
            next_id: 1,
            limit: limit.max(1),
        }
    }

    /// Returns the current state.
    pub fn state(&self) -> &S {
        &self.state
    }

    /// Applies `cmd` and pushes it onto the undo stack, clearing redo.
    ///
    /// Returns `false` and drops the command if it had no effect.
    pub fn execute(&mut self, mut cmd: Box<dyn Command<S>>) -> bool {
        if !cmd.apply(&mut self.state) {
            return false;
        }
        self.redo.clear();
        self.undo.push_back(Done {
            id: self.next_id,
            cmd,
        });
        self.next_id += 1;
        if self.undo.len() > self.limit
            && let Some(old) = self.undo.pop_front()
        {
            self.last_evicted = old.id;
            // The evicted edit stays applied. If it was part of the saved
            // state it is unchanged; otherwise the next save must still log it.
            if self.saved.first().is_some_and(|(id, _)| *id == old.id) {
                self.saved.remove(0);
            } else {
                self.evicted.push((old.id, old.cmd.record()));
            }
        }
        true
    }

    /// Reverts the most recent command. Returns `false` if there is nothing to undo.
    pub fn undo(&mut self) -> bool {
        let Some(mut done) = self.undo.pop_back() else {
            return false;
        };
        done.cmd.revert(&mut self.state);
        self.redo.push(done);
        true
    }

    /// Reverts the most recent command for good, because it has turned out to be impossible.
    ///
    /// Unlike after [`undo`](Self::undo), it cannot be redone, and neither can those that came
    /// after it: they only fit the state that it has led to. Returns `false` if there is none.
    pub fn withdraw(&mut self) -> bool {
        let Some(mut done) = self.undo.pop_back() else {
            return false;
        };
        done.cmd.revert(&mut self.state);
        self.redo.clear();
        true
    }

    /// Re-applies the most recently undone command. Returns `false` if there is nothing to redo.
    pub fn redo(&mut self) -> bool {
        let Some(mut done) = self.redo.pop() else {
            return false;
        };
        done.cmd.apply(&mut self.state);
        self.undo.push_back(done);
        true
    }

    /// Returns `true` if [`undo`](Self::undo) would do something.
    pub fn can_undo(&self) -> bool {
        !self.undo.is_empty()
    }

    /// Returns `true` if [`redo`](Self::redo) would do something.
    pub fn can_redo(&self) -> bool {
        !self.redo.is_empty()
    }

    /// Returns the label of the command that [`undo`](Self::undo) would revert.
    pub fn undo_label(&self) -> Option<&str> {
        self.undo.back().map(|d| d.cmd.label())
    }

    /// Returns the label of the command that [`redo`](Self::redo) would re-apply.
    pub fn redo_label(&self) -> Option<&str> {
        self.redo.last().map(|d| d.cmd.label())
    }

    fn common_prefix(&self) -> usize {
        self.saved
            .iter()
            .zip(&self.undo)
            .take_while(|((id, _), d)| *id == d.id)
            .count()
    }

    /// Returns `true` if the state differs from the last save.
    pub fn is_dirty(&self) -> bool {
        let p = self.common_prefix();
        !self.evicted.is_empty() || self.saved.len() != p || self.undo.len() != p
    }

    /// Returns the net changes since the last save in chronological order.
    pub fn pending_changes(&self) -> Vec<Change> {
        let p = self.common_prefix();
        let mut out: Vec<Change> = self.saved[p..]
            .iter()
            .rev()
            .map(|(_, c)| c.inverted())
            .collect();
        out.extend(self.evicted.iter().map(|(_, change)| change.clone()));
        out.extend(self.undo.iter().skip(p).map(|d| d.cmd.record()));
        out
    }

    /// Marks the current state as saved.
    pub fn mark_saved(&mut self) {
        self.mark_saved_at(self.moment());
    }

    /// Remembers the current state for [`mark_saved_at`](Self::mark_saved_at).
    pub fn moment(&self) -> Moment {
        Moment {
            applied: self.undo.iter().map(|d| (d.id, d.cmd.record())).collect(),
            last: self.next_id - 1,
        }
    }

    /// Marks the state at an earlier moment as saved, because saving takes its time and the user
    /// can go on meanwhile.
    pub fn mark_saved_at(&mut self, moment: Moment) {
        // What was applied at that moment and cannot be undone any more is part of the saved
        // state, whether it was still in `undo` then or not.
        let mut saved = moment.applied;
        saved.retain(|(id, _)| *id > self.last_evicted);
        self.evicted.retain(|(id, _)| *id > moment.last);
        self.saved = saved;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Add(i32);

    impl Command<i32> for Add {
        fn label(&self) -> &str {
            "Add"
        }
        fn apply(&mut self, s: &mut i32) -> bool {
            *s += self.0;
            self.0 != 0
        }
        fn revert(&mut self, s: &mut i32) {
            *s -= self.0;
        }
        fn record(&self) -> Change {
            Change::new("test.add", format!("+{}", self.0))
        }
    }

    fn labels(h: &History<i32>) -> Vec<String> {
        h.pending_changes()
            .into_iter()
            .map(|c| format!("{}{}", if c.reverted { "-" } else { "" }, c.label))
            .collect()
    }

    #[test]
    fn undo_and_redo() {
        let mut h = History::new(0);
        h.execute(Box::new(Add(2)));
        h.execute(Box::new(Add(3)));
        assert_eq!(*h.state(), 5);
        assert!(h.undo());
        assert_eq!(*h.state(), 2);
        assert!(h.redo());
        assert_eq!(*h.state(), 5);
        assert_eq!(h.undo_label(), Some("Add"));
        assert!(!h.redo());
    }

    #[test]
    fn new_command_clears_redo() {
        let mut h = History::new(0);
        h.execute(Box::new(Add(1)));
        h.undo();
        h.execute(Box::new(Add(10)));
        assert!(!h.can_redo());
        assert_eq!(*h.state(), 10);
    }

    #[test]
    fn dirty_follows_saved_state() {
        let mut h = History::new(0);
        assert!(!h.is_dirty());
        h.execute(Box::new(Add(1)));
        assert!(h.is_dirty());
        h.mark_saved();
        assert!(!h.is_dirty());
        h.undo();
        assert!(h.is_dirty());
        h.redo();
        assert!(!h.is_dirty(), "back at the saved state");
    }

    #[test]
    fn pending_lists_net_changes_only() {
        let mut h = History::new(0);
        h.execute(Box::new(Add(1)));
        h.execute(Box::new(Add(2)));
        h.undo();
        h.redo();
        h.execute(Box::new(Add(3)));
        h.undo();
        assert_eq!(labels(&h), ["+1", "+2"]);
    }

    #[test]
    fn undoing_saved_work_is_reported_as_reverted() {
        let mut h = History::new(0);
        h.execute(Box::new(Add(1)));
        h.execute(Box::new(Add(2)));
        h.mark_saved();
        h.undo();
        h.undo();
        h.execute(Box::new(Add(5)));
        assert_eq!(labels(&h), ["-+2", "-+1", "+5"]);
    }

    #[test]
    fn evicted_steps_are_not_forgotten() {
        let mut h = History::with_limit(0, 2);
        for n in [1, 2, 3] {
            h.execute(Box::new(Add(n)));
        }
        assert_eq!(labels(&h), ["+1", "+2", "+3"]);
        while h.undo() {}
        assert_eq!(*h.state(), 1, "the first step can no longer be undone");
        assert_eq!(labels(&h), ["+1"]);
        h.mark_saved();
        assert!(!h.is_dirty());
    }

    #[test]
    fn no_op_commands_are_dropped() {
        let mut h = History::new(0);
        assert!(!h.execute(Box::new(Add(0))));
        assert!(!h.can_undo());
        assert!(!h.is_dirty());
    }

    #[test]
    fn eviction_of_saved_steps_keeps_clean_state() {
        let mut h = History::with_limit(0, 2);
        h.execute(Box::new(Add(1)));
        h.execute(Box::new(Add(2)));
        h.mark_saved();
        h.execute(Box::new(Add(3)));
        assert_eq!(labels(&h), ["+3"]);
    }

    #[test]
    fn a_save_counts_for_the_moment_it_began() {
        let mut h = History::new(0);
        h.execute(Box::new(Add(1)));
        let moment = h.moment();
        // The user goes on while the file is being written.
        h.execute(Box::new(Add(2)));
        h.mark_saved_at(moment.clone());
        assert_eq!(labels(&h), ["+2"]);
        h.undo();
        assert!(!h.is_dirty());
        h.undo();
        assert_eq!(labels(&h), ["-+1"]);

        // The same with another history after that moment.
        h.execute(Box::new(Add(5)));
        h.mark_saved_at(moment);
        assert_eq!(labels(&h), ["-+1", "+5"]);
    }

    #[test]
    fn steps_evicted_during_a_save_are_part_of_it() {
        let mut h = History::with_limit(0, 2);
        for n in [1, 2, 3] {
            h.execute(Box::new(Add(n)));
        }
        let moment = h.moment();
        h.execute(Box::new(Add(4)));
        assert_eq!(labels(&h), ["+1", "+2", "+3", "+4"]);
        h.mark_saved_at(moment);
        assert_eq!(labels(&h), ["+4"]);
        h.undo();
        assert!(!h.is_dirty());

        // Again, with steps that have been saved before.
        h.mark_saved();
        let moment = h.moment();
        for n in [5, 6] {
            h.execute(Box::new(Add(n)));
        }
        h.mark_saved_at(moment);
        assert_eq!(labels(&h), ["+5", "+6"]);
    }

    #[test]
    fn withdrawn_steps_are_gone() {
        let mut h = History::new(0);
        h.execute(Box::new(Add(1)));
        h.execute(Box::new(Add(2)));
        assert!(h.withdraw());
        assert_eq!((*h.state(), h.can_redo()), (1, false));
        assert!(h.withdraw() && !h.withdraw());
        assert!(!h.is_dirty());
    }
}
