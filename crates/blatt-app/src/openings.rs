//! Which file is being opened, and which one waits for its password.
//!
//! Files open on threads of their own, and the user can turn to another one meanwhile. So every
//! opening has a number, and only the answers to the latest one count.

use crate::document::Locked;

/// The numbers of the openings, and the file whose password the user is being asked for.
#[derive(Default)]
pub struct Openings {
    /// Number of the latest opening; results of earlier ones are outdated.
    latest: u64,
    /// Not there while a password is being tried.
    locked: Option<Locked>,
}

impl Openings {
    /// Begins with another file and returns the number of its opening.
    ///
    /// Whatever the user has been asked before no longer matters.
    pub fn begin(&mut self) -> u64 {
        self.give_up();
        self.latest
    }

    /// Gives up the latest opening, so that nothing comes of it.
    pub fn give_up(&mut self) {
        self.latest += 1;
        self.locked = None;
    }

    /// Returns whether an answer to opening number `generation` still counts.
    pub fn is_latest(&self, generation: u64) -> bool {
        self.latest == generation
    }

    /// Returns the number of the latest opening.
    pub fn latest(&self) -> u64 {
        self.latest
    }

    /// Keeps a file until its password is there.
    pub fn wait(&mut self, locked: Locked) {
        self.locked = Some(locked);
    }

    /// Returns the file that waits for its password, to try one, and the number of its opening.
    ///
    /// There is none as long as another password is being tried.
    pub fn take_locked(&mut self) -> Option<(Locked, u64)> {
        Some((self.locked.take()?, self.latest))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::document::tests::locked;

    #[test]
    fn only_the_latest_opening_counts() {
        let mut openings = Openings::default();
        // The file on the command line opens before there is anybody to ask for a number.
        assert!(openings.is_latest(0));
        let first = openings.begin();
        let second = openings.begin();
        assert!(!openings.is_latest(0) && !openings.is_latest(first));
        assert!(openings.is_latest(second));
    }

    #[test]
    fn one_password_is_tried_at_a_time() {
        let mut openings = Openings::default();
        let number = openings.begin();
        assert!(openings.take_locked().is_none());
        openings.wait(locked("a.pdf"));
        let (file, tried) = openings.take_locked().unwrap();
        assert_eq!(tried, number);
        // Enter once more, while the first try is under way.
        assert!(openings.take_locked().is_none());
        openings.wait(file);
        assert!(openings.take_locked().is_some());
    }

    #[test]
    fn nothing_comes_of_a_password_after_giving_up() {
        let mut openings = Openings::default();
        let number = openings.begin();
        openings.wait(locked("a.pdf"));
        openings.take_locked().unwrap();
        openings.give_up();
        assert!(!openings.is_latest(number));
        openings.wait(locked("a.pdf"));
        openings.give_up();
        assert!(openings.take_locked().is_none());
    }

    #[test]
    fn another_file_replaces_the_question() {
        let mut openings = Openings::default();
        let old = openings.begin();
        openings.wait(locked("a.pdf"));
        let new = openings.begin();
        assert!(openings.take_locked().is_none());
        assert!(!openings.is_latest(old));
        openings.wait(locked("b.pdf"));
        let (file, number) = openings.take_locked().unwrap();
        assert!(file.path.ends_with("b.pdf") && number == new);
    }
}
