//! Remembers between starts which files were open, and where reading stopped.
//!
//! The UI thread only notes what happens. A thread of its own reads and writes the file, so
//! that a slow disk is never felt. Several windows share the file: each change is carried
//! out on what is in it at that moment, not on what this window has read before.

use std::fs::{self, File, TryLockError};
use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use crate::document::{Message, Outbox};
use crate::recent::{Change, Recent};
use crate::spot::Spot;

/// How long a change may wait for others to be written with it. This also keeps the disk
/// free while a document opens.
const DELAY: Duration = Duration::from_secs(1);
/// How long to wait for another window that is writing, and how often to look.
///
/// Writing takes a few milliseconds, but on a busy computer several windows can add up to a
/// second. So this only gives up on a window that hangs.
const PATIENCE: (Duration, Duration) = (Duration::from_secs(5), Duration::from_millis(5));

/// What the threads share.
struct Shared {
    path: PathBuf,
    state: Mutex<State>,
    news: Condvar,
}

#[derive(Default)]
struct State {
    /// Changes that are not in the file yet, with their numbers.
    pending: Vec<(u64, Change)>,
    last: u64,
    /// When to look at the file again.
    due: Option<Instant>,
    is_closing: bool,
}

impl Shared {
    fn state(&self) -> MutexGuard<'_, State> {
        // A panic elsewhere cannot leave a list of changes half done.
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// The memory for files; dropping it writes what is left to write.
pub struct History {
    shared: Option<Arc<Shared>>,
    thread: Option<JoinHandle<()>>,
}

/// Finds out where reading stopped, on any thread.
#[derive(Clone)]
pub struct Spots(Option<Arc<Shared>>);

impl History {
    /// Creates a memory in the file at `path`, or one that remembers nothing.
    pub fn new(path: Option<PathBuf>) -> Self {
        let shared = path.map(|path| {
            Arc::new(Shared {
                path,
                state: Mutex::default(),
                news: Condvar::new(),
            })
        });
        Self {
            shared,
            thread: None,
        }
    }

    /// Starts to read the list, which arrives as [`Message::Recent`], now and whenever it has
    /// changed. Without `writes`, it stays as it is.
    pub fn start(&mut self, outbox: Outbox, writes: bool) {
        let Some(shared) = self.shared.clone() else {
            return;
        };
        if !writes {
            self.shared = None;
        }
        shared.state().due = Some(Instant::now());
        // Without a thread nothing is remembered, and everything else works.
        self.thread = thread::Builder::new()
            .name("history".into())
            .spawn(move || run(&shared, &outbox, writes))
            .ok();
    }

    /// Returns where to look up the places in documents.
    pub fn spots(&self) -> Spots {
        Spots(self.shared.clone())
    }

    /// Notes a change, to be written soon.
    pub fn note(&self, change: Change) {
        let Some(shared) = &self.shared else { return };
        let mut state = shared.state();
        if let Change::Read { path, .. } = &change {
            // Only the latest place counts.
            state
                .pending
                .retain(|(_, old)| !matches!(old, Change::Read { path: p, .. } if p == path));
        }
        let now = Instant::now();
        // The user is waiting to see the others.
        let due = match change {
            Change::Opened { .. } | Change::Read { .. } => now + DELAY,
            Change::Remove(_) | Change::Clear => now,
        };
        state.due = Some(state.due.map_or(due, |old| old.min(due)));
        state.last += 1;
        let number = state.last;
        state.pending.push((number, change));
        drop(state);
        shared.news.notify_all();
    }

    /// Writes what is left to write and waits for it.
    pub fn finish(&mut self) {
        if let Some(shared) = &self.shared {
            shared.state().is_closing = true;
            shared.news.notify_all();
            if let Some(thread) = self.thread.take() {
                let _ = thread.join();
            }
        }
    }
}

impl Drop for History {
    fn drop(&mut self) {
        self.finish();
    }
}

impl Spots {
    /// Returns a memory without any places.
    #[cfg(test)]
    pub fn none() -> Self {
        Self(None)
    }

    /// Returns where reading stopped in a file, if that is known. This reads from the disk.
    pub fn find(&self, path: &Path) -> Option<Spot> {
        let shared = self.0.as_ref()?;
        // Taken first: a change that gets into the file meanwhile is then only done twice.
        let pending: Vec<Change> = changes(&shared.state());
        let mut recent = Recent::load(&shared.path).unwrap_or_default();
        pending.iter().for_each(|change| recent.apply(change));
        recent.spot(path)
    }
}

fn changes(state: &State) -> Vec<Change> {
    state.pending.iter().map(|(_, c)| c.clone()).collect()
}

/// Forgets everything that has been remembered so far, without waiting for it.
pub fn forget(path: PathBuf) {
    let _ = thread::Builder::new()
        .name("history".into())
        .spawn(move || {
            for path in [&path, &path.with_extension("tmp"), &lock_path(&path)] {
                // Usually there is nothing.
                let _ = fs::remove_file(path);
            }
        });
}

fn run(shared: &Shared, outbox: &Outbox, writes: bool) {
    loop {
        let mut state = shared.state();
        loop {
            let now = Instant::now();
            let wait = state.due.map(|due| due.saturating_duration_since(now));
            state = match wait {
                _ if state.is_closing => break,
                Some(Duration::ZERO) => break,
                Some(wait) => {
                    let waited = shared.news.wait_timeout(state, wait);
                    waited.unwrap_or_else(PoisonError::into_inner).0
                }
                None => {
                    let waited = shared.news.wait(state);
                    waited.unwrap_or_else(PoisonError::into_inner)
                }
            };
        }
        state.due = None;
        let is_closing = state.is_closing;
        let last = state.last;
        let changes = changes(&state);
        drop(state);

        if is_closing && changes.is_empty() {
            return;
        }
        let recent = match update(&shared.path, &changes) {
            Ok(recent) => {
                shared.state().pending.retain(|(number, _)| *number > last);
                recent
            }
            Err(e) => {
                // The changes stay pending, and the next one brings another try.
                eprintln!("blatt: cannot save the recent files: {e}");
                let mut recent = Recent::default();
                changes.iter().for_each(|change| recent.apply(change));
                recent
            }
        };
        let sent = outbox.send(Message::Recent(recent.listed().to_vec()));
        if is_closing || !writes || !sent && changes.is_empty() {
            return;
        }
    }
}

/// Carries out changes on the list in the file and returns the result.
fn update(path: &Path, changes: &[Change]) -> io::Result<Recent> {
    if changes.is_empty() {
        return Recent::load(path);
    }
    let _lock = lock(path);
    let old = Recent::load(path)?;
    let mut new = old.clone();
    changes.iter().for_each(|change| new.apply(change));
    if new != old {
        new.save(path)?;
    }
    Ok(new)
}

fn lock_path(path: &Path) -> PathBuf {
    path.with_extension("lock")
}

/// Keeps other windows from changing the list until the file returned is closed.
///
/// Two windows could otherwise read the same list and lose the change of whoever writes
/// first. If that does not work, a lost change is better than none at all.
fn lock(path: &Path) -> Option<File> {
    fs::create_dir_all(path.parent()?).ok()?;
    let file = File::options()
        .create(true)
        .write(true)
        .truncate(false)
        .open(lock_path(path))
        .ok()?;
    let start = Instant::now();
    loop {
        match file.try_lock() {
            Ok(()) => return Some(file),
            Err(TryLockError::WouldBlock) if start.elapsed() < PATIENCE.0 => {
                thread::sleep(PATIENCE.1);
            }
            // The other window hangs, or the file system has no locks.
            Err(_) => return None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::document::{self, Inbox};
    use crate::recent::Entry;

    const WAIT: Duration = Duration::from_secs(20);

    struct Folder(PathBuf);

    impl Folder {
        fn new(name: &str) -> Self {
            let id = std::process::id();
            let folder = std::env::temp_dir().join(format!("blatt-history-{name}-{id}"));
            let _ = fs::remove_dir_all(&folder);
            Self(folder)
        }

        fn list(&self) -> PathBuf {
            self.0.join("recent.txt")
        }

        /// Opens the memory like one more window does.
        fn open(&self, writes: bool) -> (History, Inbox) {
            let (outbox, inbox) = document::channel(|| {});
            let mut history = History::new(Some(self.list()));
            history.start(outbox, writes);
            assert!(inbox.wait(WAIT).is_some(), "the list comes first");
            (history, inbox)
        }
    }

    impl Drop for Folder {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn file(name: &str) -> PathBuf {
        std::env::temp_dir().join(name)
    }

    fn on(page: u32) -> Spot {
        Spot { page, corner: None }
    }

    fn opened(name: &str) -> Change {
        Change::Opened {
            path: file(name),
            spot: on(0),
            pages: 9,
        }
    }

    fn read(name: &str, page: u32) -> Change {
        Change::Read {
            path: file(name),
            spot: on(page),
        }
    }

    fn next(inbox: &Inbox) -> Vec<Entry> {
        match inbox.wait(WAIT) {
            Some(Message::Recent(list)) => list,
            _ => panic!("expected the list"),
        }
    }

    #[test]
    fn places_are_known_before_they_are_written() {
        let folder = Folder::new("pending");
        let (history, _inbox) = folder.open(true);
        history.note(opened("a.pdf"));
        history.note(read("a.pdf", 3));
        history.note(read("a.pdf", 5));
        assert_eq!(history.spots().find(&file("a.pdf")), Some(on(5)));
        assert!(!folder.list().exists(), "writing can wait");
        assert_eq!(history.shared.as_ref().unwrap().state().pending.len(), 2);
    }

    #[test]
    fn two_windows_keep_what_the_other_one_has_written() {
        let folder = Folder::new("windows");
        let (mut one, _one) = folder.open(true);
        let (mut two, _two) = folder.open(true);
        one.note(opened("a.pdf"));
        two.note(opened("b.pdf"));
        two.note(read("b.pdf", 7));
        two.finish();
        one.note(read("a.pdf", 4));
        one.finish();
        let recent = Recent::load(&folder.list()).unwrap();
        assert_eq!(recent.spot(&file("a.pdf")), Some(on(4)));
        assert_eq!(recent.spot(&file("b.pdf")), Some(on(7)));
    }

    #[test]
    fn many_windows_at_once_lose_nothing() {
        let folder = Folder::new("many");
        thread::scope(|scope| {
            for window in 0..8 {
                let folder = &folder;
                scope.spawn(move || {
                    for i in 0..10 {
                        let (mut history, _inbox) = folder.open(true);
                        history.note(opened(&format!("{window}-{i}.pdf")));
                        history.finish();
                    }
                });
            }
        });
        let recent = Recent::load(&folder.list()).unwrap();
        for window in 0..8 {
            for i in 0..10 {
                let name = file(&format!("{window}-{i}.pdf"));
                assert!(recent.spot(&name).is_some(), "{name:?}");
            }
        }
    }

    #[test]
    fn what_another_window_has_cleared_stays_away() {
        let folder = Folder::new("cleared");
        let (mut one, _one) = folder.open(true);
        one.note(opened("a.pdf"));
        // Removing something else gets the list written at once.
        one.note(Change::Remove(file("b.pdf")));
        assert_eq!(next(&_one).len(), 1);
        let (mut two, inbox) = folder.open(true);
        two.note(Change::Clear);
        assert_eq!(next(&inbox), []);
        two.finish();
        one.note(read("a.pdf", 8));
        one.finish();
        assert!(!folder.list().exists());
    }

    #[test]
    fn a_reader_changes_nothing() {
        let folder = Folder::new("reader");
        let (mut writer, _inbox) = folder.open(true);
        writer.note(opened("a.pdf"));
        writer.finish();
        let before = fs::read(folder.list()).unwrap();
        let (mut reader, _inbox) = folder.open(false);
        reader.note(Change::Clear);
        reader.finish();
        assert_eq!(fs::read(folder.list()).unwrap(), before);
    }

    #[test]
    fn a_file_that_cannot_be_read_is_left_alone() {
        let folder = Folder::new("unreadable");
        // A folder in place of the file.
        fs::create_dir_all(folder.list()).unwrap();
        let (outbox, inbox) = document::channel(|| {});
        let mut history = History::new(Some(folder.list()));
        history.start(outbox, true);
        assert_eq!(next(&inbox), []);
        history.note(opened("a.pdf"));
        history.note(Change::Remove(file("b.pdf")));
        // The list still works in this window.
        assert_eq!(next(&inbox).len(), 1);
        assert_eq!(history.spots().find(&file("a.pdf")), Some(on(0)));
        history.finish();
        assert!(folder.list().is_dir());
    }

    #[test]
    fn nothing_is_remembered_without_a_file() {
        let (outbox, inbox) = document::channel(|| {});
        let mut history = History::new(None);
        history.start(outbox, true);
        history.note(opened("a.pdf"));
        assert_eq!(history.spots().find(&file("a.pdf")), None);
        history.finish();
        assert!(inbox.is_closed());
    }
}
