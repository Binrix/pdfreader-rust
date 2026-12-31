//! Writes the changed document to the disk, away from the UI thread.

use std::fmt;
use std::path::PathBuf;
use std::thread;

use blatt_pdf::EditError;
use blatt_save::Stamp;

use crate::document::{Message, Outbox};
use crate::edits::{Snapshot, Time};

/// Where to save a document.
#[derive(Debug, Clone, PartialEq)]
pub struct Target {
    /// Absolute.
    pub path: PathBuf,
    /// What the file there has to be like. Without it, any file is replaced, because the user
    /// has agreed to that.
    pub expected: Option<Stamp>,
}

/// Why a document has not been saved. The file on the disk is as it was.
#[derive(Debug)]
pub enum SaveError {
    /// The changes cannot be written into this document.
    Edit(EditError),
    File(blatt_save::SaveError),
}

impl fmt::Display for SaveError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Edit(
                e @ (EditError::Encrypted | EditError::WrongKey | EditError::NoRandomNumbers),
            ) => write!(f, "The changes cannot be protected: {e}."),
            Self::Edit(e) => write!(f, "The changed document would be damaged: {e}."),
            Self::File(e) => e.fmt(f),
        }
    }
}

impl std::error::Error for SaveError {}

impl From<std::io::Error> for SaveError {
    fn from(e: std::io::Error) -> Self {
        Self::File(e.into())
    }
}

/// A save that has ended.
pub struct Saved {
    pub target: Target,
    /// What the document was like when it began.
    pub time: Time,
    pub result: Result<Stamp, SaveError>,
}

/// Saves the document that is opened as number `generation`. What has come of it arrives as
/// [`Message::Saved`].
pub fn start(snapshot: Snapshot, target: Target, generation: u64, outbox: Outbox) {
    let time = snapshot.time.clone();
    let answer = {
        let (target, outbox) = (target.clone(), outbox.clone());
        move |result| {
            let saved = Saved {
                target,
                time,
                result,
            };
            outbox.send(Message::Saved { generation, saved });
        }
    };
    let writing = {
        let answer = answer.clone();
        thread::Builder::new()
            .name("save".into())
            .spawn(move || answer(save(snapshot, &target)))
    };
    if let Err(e) = writing {
        answer(Err(e.into()));
    }
}

fn save(snapshot: Snapshot, target: &Target) -> Result<Stamp, SaveError> {
    let file = snapshot.file_to_save().map_err(SaveError::Edit)?;
    blatt_save::save(&target.path, file.data(), target.expected).map_err(SaveError::File)
}

#[cfg(test)]
mod tests {
    use blatt_testkit::pdf;

    use super::*;
    use crate::document::tests::TempFile;
    use crate::edits::tests::{Desk, sizes};
    use crate::page_map::tests::{delete, move_to};

    fn page() -> Vec<u8> {
        pdf::document([("/MediaBox [0 0 200 300]", "")]).to_vec()
    }

    impl Desk {
        /// Saves the document and waits for the end of it.
        fn save(&self, expected: Option<Stamp>) -> Result<Stamp, SaveError> {
            let target = Target {
                path: self.document.path.clone(),
                expected,
            };
            start(self.snapshot(), target, 7, self.outbox.clone());
            let is_saved = |m: &Message| matches!(m, Message::Saved { generation: 7, .. });
            match self.wait(is_saved) {
                Message::Saved { saved, .. } => saved.result,
                _ => unreachable!(),
            }
        }
    }

    #[test]
    fn what_is_shown_gets_onto_the_disk() {
        let file = TempFile::new("save.pdf", &page());
        let mut desk = Desk::new(&file, "").unwrap();
        let edit = desk.turn(0);
        desk.settle(edit);
        let stamp = desk.save(Some(desk.document.edits.stamp)).unwrap();
        let (saved, on_disk) = blatt_save::read(&file.0).unwrap();
        assert_eq!(on_disk, stamp);
        assert_eq!(saved, desk.document.latest.file().data()[..]);
        assert_eq!(sizes(&blatt_render::PdfFile::new(saved)), [(300, 200)]);

        // The next save starts from the opened file again, so nothing piles up.
        desk.turn(0);
        desk.save(Some(stamp)).unwrap();
        let again = blatt_save::read(&file.0).unwrap().0;
        assert!(again.starts_with(&page()));
        assert_eq!(sizes(&blatt_render::PdfFile::new(again)), [(200, 300)]);
    }

    #[test]
    fn what_another_program_has_written_stays() {
        let file = TempFile::new("theirs.pdf", &page());
        let mut desk = Desk::new(&file, "").unwrap();
        desk.turn(0);
        std::fs::write(&file.0, "theirs").unwrap();
        let error = desk.save(Some(desk.document.edits.stamp));
        assert!(matches!(
            error,
            Err(SaveError::File(blatt_save::SaveError::Changed))
        ));
        assert_eq!(std::fs::read(&file.0).unwrap(), b"theirs");
        // Unless the user wants it.
        desk.save(None).unwrap();
        assert!(std::fs::read(&file.0).unwrap().starts_with(&page()));
    }

    /// Turns the first page of every file in the folder `BLATT_CORPUS` to the right and saves
    /// the result to the folder `BLATT_SAVED`, for `tools/check-saved-with-windows.ps1`.
    #[test]
    #[ignore = "needs the test corpus and a folder for the results"]
    fn the_first_page_of_every_file_can_be_turned_and_saved() {
        save_all(|desk| {
            desk.turn(0);
            true
        });
    }

    /// Does the same, but deletes the first page and moves the next one to the end. The tool needs
    /// `-Moved` for that.
    #[test]
    #[ignore = "needs the test corpus and a folder for the results"]
    fn pages_of_every_file_can_be_deleted_moved_and_saved() {
        save_all(|desk| {
            let count = desk.document.edits.pages().len();
            if count > 1 {
                desk.edit(delete(&[0]));
            }
            if count > 2 {
                desk.edit(move_to(&[0], count - 1));
            }
            count > 1
        });
    }

    /// Changes a copy of every file with `edit`, unless that returns `false`, and saves it.
    fn save_all(edit: impl Fn(&mut Desk) -> bool) {
        let folder = |name| PathBuf::from(std::env::var_os(name).expect(name));
        let (corpus, results) = (folder("BLATT_CORPUS"), folder("BLATT_SAVED"));
        std::fs::create_dir_all(&results).unwrap();
        let mut outcomes = std::collections::BTreeMap::<String, Vec<String>>::new();
        for entry in std::fs::read_dir(corpus).unwrap() {
            let path = entry.unwrap().path();
            let name = path.file_name().unwrap().to_string_lossy().into_owned();
            if !name.ends_with(".pdf") {
                continue;
            }
            // Only ever a copy.
            let result = results.join(&name);
            std::fs::copy(&path, &result).unwrap();
            let outcome = match Desk::try_open(&result, "asdfasdf") {
                None => "does not open".into(),
                Some(Err(refusal)) => refusal.to_string(),
                Some(Ok(mut desk)) => {
                    let caution = desk.document.edits.caution();
                    if edit(&mut desk) {
                        let saved = desk.save(Some(desk.document.edits.stamp));
                        saved.map_or_else(|e| e.to_string(), |_| format!("saved, {caution:?}"))
                    } else {
                        "nothing to change".into()
                    }
                }
            };
            if !outcome.starts_with("saved") {
                std::fs::remove_file(&result).unwrap();
            }
            outcomes.entry(outcome).or_default().push(name);
        }
        for (outcome, names) in outcomes {
            println!("{} {outcome}: {}", names.len(), names.join(", "));
        }
    }
}
