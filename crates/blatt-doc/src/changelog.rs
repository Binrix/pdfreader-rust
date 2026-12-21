//! Change log that travels with the file.
//!
//! Rules:
//!
//! - **Opt-in.** Only people who switched it on for themselves are recorded
//!   ([`Recording::On`]); the default is [`Recording::Off`].
//! - **Gaps stay visible.** Saving a document that already has a log without
//!   recording adds an [`Entry::Unrecorded`] with nothing but the revision
//!   number. Otherwise the log would pretend to be complete.
//! - **Clean save** removes the whole log. If there was one, a single
//!   [`Entry::Sanitized`] marker remains. The writer must rewrite the file
//!   from scratch at the same time, or old revisions stay in the bytes.
//!
//! The log is stored in the catalog under `/PieceInfo /Blatt`. It is a hint,
//! not proof: anyone editing the file directly can change it. Only signatures
//! per revision make it verifiable.

use std::fmt;

use crate::Change;

/// Whether, and under which name, the current user is recorded.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum Recording {
    #[default]
    Off,
    /// Records changes; `author: None` records them anonymously.
    On { author: Option<String> },
}

/// One entry of the change log.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Entry {
    /// A recorded revision.
    Revision {
        /// Revision number in the file, counted by `%%EOF` markers.
        number: u32,
        author: Option<String>,
        /// Seconds since the Unix epoch.
        time: u64,
        changes: Vec<Change>,
    },
    /// Someone saved without recording.
    ///
    /// Deliberately carries no author, time or content.
    Unrecorded { number: u32 },
    /// The file was saved clean and all earlier entries were removed.
    ///
    /// Deliberately carries no author.
    Sanitized {
        /// Seconds since the Unix epoch.
        time: u64,
    },
}

impl fmt::Display for Entry {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Revision {
                number,
                author,
                changes,
                ..
            } => {
                write!(f, "Revision {number}")?;
                if let Some(a) = author {
                    write!(f, " · {a}")?;
                }
                let n = changes.len();
                write!(f, " · {n} {}", if n == 1 { "change" } else { "changes" })
            }
            Self::Unrecorded { number } => write!(f, "Revision {number} · not recorded"),
            Self::Sanitized { .. } => f.write_str("Saved clean · earlier history removed"),
        }
    }
}

/// The change log of a document.
///
/// # Examples
///
/// ```
/// use blatt_doc::{Change, ChangeLog, Entry, Recording};
///
/// let mut log = ChangeLog::default();
/// let me = Recording::On { author: Some("Anna".into()) };
/// log.record_save(2, &me, vec![Change::new("core.page.rotate", "Rotated page 1 by 90°")], 1_766_000_000);
/// log.record_clean_save(1_766_100_000);
/// assert_eq!(log.entries(), [Entry::Sanitized { time: 1_766_100_000 }]);
/// ```
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ChangeLog {
    entries: Vec<Entry>,
}

impl ChangeLog {
    /// Creates a log from entries read from a file.
    pub fn from_entries(entries: Vec<Entry>) -> Self {
        Self { entries }
    }

    /// Returns all entries, oldest first.
    pub fn entries(&self) -> &[Entry] {
        &self.entries
    }

    /// Returns `true` if the log has no entries.
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// Records an ordinary, incremental save as revision `number`.
    ///
    /// Adds nothing if `changes` is empty. Without opt-in it adds an
    /// [`Entry::Unrecorded`] only if the log already has entries.
    pub fn record_save(
        &mut self,
        number: u32,
        recording: &Recording,
        changes: Vec<Change>,
        time: u64,
    ) {
        if changes.is_empty() {
            return;
        }
        match recording {
            Recording::On { author } => self.entries.push(Entry::Revision {
                number,
                author: author.clone(),
                time,
                changes,
            }),
            Recording::Off if !self.entries.is_empty() => {
                self.entries.push(Entry::Unrecorded { number });
            }
            Recording::Off => {}
        }
    }

    /// Records a clean save: all entries are removed, and if there were any,
    /// a single [`Entry::Sanitized`] marker replaces them.
    ///
    /// The marker is written regardless of [`Recording`], because hiding that
    /// a log existed would defeat its purpose.
    pub fn record_clean_save(&mut self, time: u64) {
        let had_history = !self.entries.is_empty();
        self.entries.clear();
        if had_history {
            self.entries.push(Entry::Sanitized { time });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rotate() -> Vec<Change> {
        vec![Change::new("core.page.rotate", "Rotated page 1 by 90°")]
    }

    fn anna() -> Recording {
        Recording::On {
            author: Some("Anna".into()),
        }
    }

    fn lines(log: &ChangeLog) -> Vec<String> {
        log.entries().iter().map(ToString::to_string).collect()
    }

    #[test]
    fn off_by_default_and_records_nothing() {
        let mut log = ChangeLog::default();
        log.record_save(2, &Recording::default(), rotate(), 100);
        assert!(log.is_empty());
    }

    #[test]
    fn opt_in_records_revision() {
        let mut log = ChangeLog::default();
        log.record_save(2, &anna(), rotate(), 100);
        assert_eq!(lines(&log), ["Revision 2 · Anna · 1 change"]);
    }

    #[test]
    fn saving_without_changes_adds_nothing() {
        let mut log = ChangeLog::default();
        log.record_save(2, &anna(), Vec::new(), 100);
        assert!(log.is_empty());
    }

    #[test]
    fn unrecorded_save_leaves_a_gap_marker() {
        let mut log = ChangeLog::default();
        log.record_save(2, &anna(), rotate(), 100);
        log.record_save(3, &Recording::Off, rotate(), 200);
        assert_eq!(
            log.entries()[1],
            Entry::Unrecorded { number: 3 },
            "no author, time or content"
        );
    }

    #[test]
    fn clean_save_replaces_history_with_marker() {
        let mut log = ChangeLog::default();
        log.record_save(2, &anna(), rotate(), 100);
        log.record_save(3, &Recording::Off, rotate(), 200);
        log.record_clean_save(300);
        assert_eq!(log.entries(), [Entry::Sanitized { time: 300 }]);
        assert_eq!(lines(&log), ["Saved clean · earlier history removed"]);
    }

    #[test]
    fn clean_save_without_history_leaves_nothing() {
        let mut log = ChangeLog::default();
        log.record_clean_save(300);
        assert!(log.is_empty());
    }

    #[test]
    fn history_continues_after_marker() {
        let mut log = ChangeLog::default();
        log.record_save(2, &anna(), rotate(), 100);
        log.record_clean_save(300);
        log.record_clean_save(400);
        log.record_save(2, &Recording::On { author: None }, rotate(), 500);
        assert_eq!(
            lines(&log),
            [
                "Saved clean · earlier history removed",
                "Revision 2 · 1 change"
            ]
        );
    }
}
