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

/// Undo/redo stack that tracks the saved state.
///
/// It reports *net* changes since the last save: an edit that was undone and
/// redone does not appear, and undoing an already saved edit appears as a
/// reverted change.
///
/// # Examples
///
/// ```
/// use blatt_doc::{History, Pages, RotatePage};
///
/// let mut pages = Pages::from_count(3);
/// let mut history = History::new();
/// history.execute(Box::new(RotatePage::new(0)), &mut pages);
/// assert!(history.is_dirty());
///
/// history.mark_saved();
/// history.undo(&mut pages);
/// assert!(history.pending_changes()[0].reverted);
/// ```
pub struct History<S> {
    undo: VecDeque<Done<S>>,
    redo: Vec<Done<S>>,
    saved: Vec<(u64, Change)>,
    // Commands executed since the last save that no longer fit into `undo`.
    // They can't be undone any more but still belong into the next log entry.
    evicted: Vec<Change>,
    next_id: u64,
    limit: usize,
}

impl<S> Default for History<S> {
    fn default() -> Self {
        Self::new()
    }
}

impl<S> History<S> {
    /// Number of undo steps kept by [`History::new`].
    pub const DEFAULT_LIMIT: usize = 1000;

    /// Creates an empty history with [`DEFAULT_LIMIT`](Self::DEFAULT_LIMIT) undo steps.
    pub fn new() -> Self {
        Self::with_limit(Self::DEFAULT_LIMIT)
    }

    /// Creates an empty history that keeps at most `limit` undo steps (at least one).
    pub fn with_limit(limit: usize) -> Self {
        Self {
            undo: VecDeque::new(),
            redo: Vec::new(),
            saved: Vec::new(),
            evicted: Vec::new(),
            next_id: 1,
            limit: limit.max(1),
        }
    }

    /// Applies `cmd` to `state` and pushes it onto the undo stack, clearing redo.
    ///
    /// Returns `false` and drops the command if it had no effect.
    pub fn execute(&mut self, mut cmd: Box<dyn Command<S>>, state: &mut S) -> bool {
        if !cmd.apply(state) {
            return false;
        }
        self.redo.clear();
        self.undo.push_back(Done {
            id: self.next_id,
            cmd,
        });
        self.next_id += 1;
        if self.undo.len() > self.limit {
            if let Some(old) = self.undo.pop_front() {
                // The evicted edit stays applied. If it was part of the saved
                // state it is unchanged; otherwise the next save must still log it.
                if self.saved.first().is_some_and(|(id, _)| *id == old.id) {
                    self.saved.remove(0);
                } else {
                    self.evicted.push(old.cmd.record());
                }
            }
        }
        true
    }

    /// Reverts the most recent command. Returns `false` if there is nothing to undo.
    pub fn undo(&mut self, state: &mut S) -> bool {
        let Some(mut done) = self.undo.pop_back() else {
            return false;
        };
        done.cmd.revert(state);
        self.redo.push(done);
        true
    }

    /// Re-applies the most recently undone command. Returns `false` if there is nothing to redo.
    pub fn redo(&mut self, state: &mut S) -> bool {
        let Some(mut done) = self.redo.pop() else {
            return false;
        };
        done.cmd.apply(state);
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
        out.extend(self.evicted.iter().cloned());
        out.extend(self.undo.iter().skip(p).map(|d| d.cmd.record()));
        out
    }

    /// Marks the current state as saved.
    pub fn mark_saved(&mut self) {
        self.saved = self.undo.iter().map(|d| (d.id, d.cmd.record())).collect();
        self.evicted.clear();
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
        let (mut h, mut s) = (History::new(), 0);
        h.execute(Box::new(Add(2)), &mut s);
        h.execute(Box::new(Add(3)), &mut s);
        assert_eq!(s, 5);
        assert!(h.undo(&mut s));
        assert_eq!(s, 2);
        assert!(h.redo(&mut s));
        assert_eq!(s, 5);
        assert_eq!(h.undo_label(), Some("Add"));
        assert!(!h.redo(&mut s));
    }

    #[test]
    fn new_command_clears_redo() {
        let (mut h, mut s) = (History::new(), 0);
        h.execute(Box::new(Add(1)), &mut s);
        h.undo(&mut s);
        h.execute(Box::new(Add(10)), &mut s);
        assert!(!h.can_redo());
        assert_eq!(s, 10);
    }

    #[test]
    fn dirty_follows_saved_state() {
        let (mut h, mut s) = (History::new(), 0);
        assert!(!h.is_dirty());
        h.execute(Box::new(Add(1)), &mut s);
        assert!(h.is_dirty());
        h.mark_saved();
        assert!(!h.is_dirty());
        h.undo(&mut s);
        assert!(h.is_dirty());
        h.redo(&mut s);
        assert!(!h.is_dirty(), "back at the saved state");
    }

    #[test]
    fn pending_lists_net_changes_only() {
        let (mut h, mut s) = (History::new(), 0);
        h.execute(Box::new(Add(1)), &mut s);
        h.execute(Box::new(Add(2)), &mut s);
        h.undo(&mut s);
        h.redo(&mut s);
        h.execute(Box::new(Add(3)), &mut s);
        h.undo(&mut s);
        assert_eq!(labels(&h), ["+1", "+2"]);
    }

    #[test]
    fn undoing_saved_work_is_reported_as_reverted() {
        let (mut h, mut s) = (History::new(), 0);
        h.execute(Box::new(Add(1)), &mut s);
        h.execute(Box::new(Add(2)), &mut s);
        h.mark_saved();
        h.undo(&mut s);
        h.undo(&mut s);
        h.execute(Box::new(Add(5)), &mut s);
        assert_eq!(labels(&h), ["-+2", "-+1", "+5"]);
    }

    #[test]
    fn evicted_steps_are_not_forgotten() {
        let (mut h, mut s) = (History::with_limit(2), 0);
        for n in [1, 2, 3] {
            h.execute(Box::new(Add(n)), &mut s);
        }
        assert_eq!(labels(&h), ["+1", "+2", "+3"]);
        while h.undo(&mut s) {}
        assert_eq!(s, 1, "the first step can no longer be undone");
        assert_eq!(labels(&h), ["+1"]);
        h.mark_saved();
        assert!(!h.is_dirty());
    }

    #[test]
    fn no_op_commands_are_dropped() {
        let (mut h, mut s) = (History::new(), 0);
        assert!(!h.execute(Box::new(Add(0)), &mut s));
        assert!(!h.can_undo());
        assert!(!h.is_dirty());
    }

    #[test]
    fn eviction_of_saved_steps_keeps_clean_state() {
        let (mut h, mut s) = (History::with_limit(2), 0);
        h.execute(Box::new(Add(1)), &mut s);
        h.execute(Box::new(Add(2)), &mut s);
        h.mark_saved();
        h.execute(Box::new(Add(3)), &mut s);
        assert_eq!(labels(&h), ["+3"]);
    }
}
