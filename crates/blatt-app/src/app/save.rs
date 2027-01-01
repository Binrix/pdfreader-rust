//! Saving the document, and what the user has to be asked for that and before something is lost.

use std::path::PathBuf;

use blatt_doc::AnnotationId;
use slint::ComponentHandle;

use super::App;
use crate::document::{self, Opened};
use crate::edits::Caution;
use crate::file_dialog::{self, FileDialog};
use crate::recent;
use crate::saving::{self, SaveError, Saved, Target};
use crate::ui::Answer;

/// What the user wants to do that ends the document, and has to wait until it is saved.
pub enum Next {
    Quit,
    /// Open another file.
    Open(PathBuf),
    /// Show another document, which has opened while this one was being changed.
    Show(Box<Opened>),
}

/// What the window asks, and with it the meaning of the answers.
#[derive(Debug, Clone, PartialEq)]
enum Question {
    /// Whether to save before something else.
    Unsaved,
    /// Whether to save although the document is signed or damaged.
    Caution(Caution),
    /// Whether to replace the file, which somebody else has changed.
    Changed(PathBuf),
    /// Where to save instead, because it does not work here.
    Failed,
    /// Whether to delete markings or notes although comments go as well.
    Comments(Lost),
}

/// Annotations that are about to go with what people have written about them.
#[derive(Debug, Clone, PartialEq)]
pub struct Lost {
    pub ids: Vec<AnnotationId>,
    /// Whether all of them are notes, whose own text goes without saying.
    pub are_notes: bool,
}

/// Everything about saving the open document.
#[derive(Default)]
pub struct Saving {
    question: Option<Question>,
    next: Option<Next>,
    /// Whether the disk is being written to.
    is_writing: bool,
    /// The opening that may replace the document, whose changes the user has given up, and the
    /// number of the last edit at that time.
    given_up: Option<(u64, u64)>,
}

impl Saving {
    /// Returns the document opened as number `generation` if it waits for an answer to be shown.
    pub fn waiting(&mut self, generation: u64) -> Option<&mut Opened> {
        match &mut self.next {
            Some(Next::Show(document)) if document.generation == generation => Some(document),
            _ => None,
        }
    }
}

impl App {
    fn is_unsaved(&self) -> bool {
        let document = self.document.as_ref();
        document.is_some_and(|document| document.edits.is_unsaved())
    }

    /// Returns whether the document may go. If not, the user is asked first, and `next` happens
    /// by itself once everything is saved, or once they do not want that.
    pub(super) fn may_leave(&mut self, next: Next) -> bool {
        self.finish_writing();
        if self.saving.is_writing {
            // It is going to be saved in a moment.
            self.saving.next = Some(next);
            return false;
        }
        if !self.is_unsaved() {
            return true;
        }
        self.saving.next = Some(next);
        self.ask(Question::Unsaved);
        false
    }

    /// Returns whether a document that has opened may take the place of the one that is there.
    /// If not, the user is asked, and it does so later.
    pub(super) fn may_show(&mut self, document: Opened) -> Option<Opened> {
        let edit = self.document.as_ref().map(|d| d.edits.number());
        let is_given_up = self.saving.given_up == edit.map(|edit| (document.generation, edit));
        if is_given_up || !self.is_unsaved() && !self.saving.is_writing {
            return Some(document);
        }
        self.may_leave(Next::Show(Box::new(document)));
        None
    }

    /// Saves the document, because the user wants just that.
    ///
    /// Something can still be waiting for a save: whoever has closed the dialog for a copy has
    /// changed their mind about that as well.
    pub(super) fn save_only(&mut self) {
        if !self.saving.is_writing {
            self.saving.next = None;
        }
        self.save();
    }

    /// Does the same as [`save_only`](Self::save_only), but asks where to.
    pub(super) fn save_only_as(&mut self) {
        if !self.saving.is_writing {
            self.saving.next = None;
        }
        self.save_as();
    }

    /// Saves the document where it is.
    fn save(&mut self) {
        let Some(document) = self.document.as_ref().filter(|_| !self.saving.is_writing) else {
            return;
        };
        if !document.edits.is_unsaved() {
            return self.notify("There is nothing to save");
        }
        if let Some(caution) = document.edits.caution() {
            return self.ask(Question::Caution(caution));
        }
        let target = Target {
            path: document.path.clone(),
            expected: Some(document.edits.stamp),
        };
        self.write(target);
    }

    /// Asks where to save the document.
    fn save_as(&mut self) {
        let (Some(ui), Some(document)) = (self.ui.upgrade(), &self.document) else {
            return;
        };
        if self.saving.is_writing || self.file_dialog.as_ref().is_some_and(FileDialog::is_open) {
            return;
        }
        match file_dialog::save(ui.window(), &document.path) {
            Ok(dialog) => self.file_dialog = Some(dialog),
            Err(e) => self.show_error("Cannot ask where to save", &e.to_string()),
        }
    }

    /// Saves the document to the file that the user has chosen in the dialog, which has already
    /// asked them if there is one with that name.
    pub fn save_to(&mut self, path: PathBuf) {
        self.file_dialog = None;
        if self.document.is_some() && !self.saving.is_writing {
            self.write(Target {
                path: recent::absolute(&path),
                expected: None,
            });
        }
    }

    fn write(&mut self, target: Target) {
        let Some(document) = &self.document else {
            return;
        };
        self.saving.is_writing = true;
        let (number, file) = document.latest.numbered_file();
        let snapshot = document.edits.snapshot((number, file));
        saving::start(snapshot, target, document.generation, self.outbox.clone());
        self.show_saving();
    }

    /// Takes in what has become of a save.
    pub(super) fn saved(&mut self, generation: u64, saved: Saved) {
        self.saving.is_writing = false;
        self.show_saving();
        #[cfg(feature = "bench")]
        if let Some(bench) = &mut self.bench {
            bench.saved(saved.result.as_ref().err().map(ToString::to_string));
        }
        let Some(document) = self.document_of(generation) else {
            return;
        };
        let Saved {
            target,
            time,
            result,
        } = saved;
        let name = document::display_name(&target.path);
        match result {
            Ok(stamp) => {
                let pages = document.edits.on_disk().len();
                document.edits.saved(time, stamp);
                let is_elsewhere = !recent::is_same(&document.path, &target.path);
                let is_other = is_elsewhere || pages != document.edits.on_disk().len();
                document.path = target.path;
                if let Some(ui) = self.ui.upgrade() {
                    ui.set_document_name(name.as_str().into());
                }
                if is_other {
                    self.note_opened();
                }
                self.show_edits();
                self.notify(&format!("Saved “{name}”"));
                self.go_on();
            }
            Err(SaveError::File(blatt_save::SaveError::Changed)) => {
                self.ask(Question::Changed(target.path));
            }
            Err(e) => self.ask_about(Question::Failed, &name, &e.to_string()),
        }
    }

    /// Goes on with what had to wait for the save.
    fn go_on(&mut self) {
        let Some(next) = self.saving.next.take() else {
            return;
        };
        // The user can have changed something else while the disk was busy.
        if self.is_unsaved() {
            self.saving.next = Some(next);
            return self.ask(Question::Unsaved);
        }
        self.leave_for(next);
    }

    fn leave_for(&mut self, next: Next) {
        match next {
            Next::Open(path) => self.open_now(path),
            Next::Show(document) => self.opened(*document),
            Next::Quit => {
                #[cfg(windows)]
                if !self.may_quit() {
                    return;
                }
                let _ = slint::quit_event_loop();
            }
        }
    }

    fn ask(&mut self, question: Question) {
        let name = self
            .document
            .as_ref()
            .map(|d| document::display_name(&d.path));
        self.ask_about(question, &name.unwrap_or_default(), "");
    }

    /// Asks whether to delete markings or notes that people have commented on.
    pub(super) fn ask_about_comments(&mut self, lost: Lost, comments: &[String]) {
        self.ask_about(Question::Comments(lost), "", &quoted(comments));
    }

    /// Asks a question about the file `name`; `reason` tells why something has failed, or what
    /// would be lost.
    fn ask_about(&mut self, question: Question, name: &str, reason: &str) {
        let Some(ui) = self.ui.upgrade() else { return };
        let words = question.words(name, reason);
        ui.set_question_title(words.title.into());
        ui.set_question_text(words.text.into());
        ui.set_question_first(words.first.into());
        ui.set_question_second(words.second.into());
        // There is room for one dialog, and this one needs an answer.
        ui.set_shows_about(false);
        if ui.get_asks_password() {
            self.cancel_password();
        }
        ui.set_asks_question(true);
        self.saving.question = Some(question);
    }

    /// Carries out what the user has answered.
    pub(super) fn answer(&mut self, answer: Answer) {
        let Some(question) = self.saving.question.take() else {
            return;
        };
        if let Some(ui) = self.ui.upgrade() {
            ui.set_asks_question(false);
        }
        match (question, answer) {
            (Question::Comments(lost), Answer::First) => self.delete_marks_now(lost.ids),
            (Question::Comments(_), _) => {}
            (_, Answer::Cancel) => self.saving.next = None,
            (Question::Unsaved, Answer::First) => self.save(),
            (Question::Unsaved, Answer::Second) => self.give_up(),
            // A copy leaves the signature as it is.
            (Question::Caution(Caution::Signed), Answer::First) => self.save_as(),
            (Question::Caution(Caution::Damaged), Answer::Second) => self.save_as(),
            (Question::Caution(_), _) => {
                if let Some(document) = &mut self.document {
                    document.edits.is_warned = true;
                }
                self.save();
            }
            (Question::Changed(path), Answer::Second) => self.write(Target {
                path,
                expected: None,
            }),
            (Question::Changed(_) | Question::Failed, _) => self.save_as(),
        }
    }

    /// Goes on without saving. The changes are lost once another document is there.
    fn give_up(&mut self) {
        let Some(next) = self.saving.next.take() else {
            return;
        };
        self.leave_for(next);
        if let Some(document) = &self.document {
            self.saving.given_up = Some((self.openings.latest(), document.edits.number()));
        }
    }

    /// Forgets everything about saving, because another document is there.
    pub(super) fn forget_saving(&mut self) {
        self.saving = Saving::default();
        if let Some(ui) = self.ui.upgrade() {
            ui.set_asks_question(false);
        }
        self.show_saving();
    }

    fn show_saving(&self) {
        if let Some(ui) = self.ui.upgrade() {
            ui.set_saving(self.saving.is_writing);
        }
    }
}

/// What the window says.
#[derive(Debug, PartialEq, Eq)]
struct Words {
    title: String,
    text: String,
    /// The answers besides “Cancel”; the first one is proposed. The second can be empty.
    first: &'static str,
    second: &'static str,
}

/// Repeats comments for the user, at least the beginning of some of them.
fn quoted(comments: &[String]) -> String {
    const MOST: usize = 3;
    const LONGEST: usize = 120;
    let quote = |comment: &String| {
        let line = comment.split_whitespace().collect::<Vec<_>>().join(" ");
        match line.char_indices().nth(LONGEST) {
            Some((end, _)) => format!("“{} …”", line[..end].trim_end()),
            None => format!("“{line}”"),
        }
    };
    let mut text = comments.iter().take(MOST).map(quote).collect::<Vec<_>>();
    match comments.len().saturating_sub(MOST) {
        0 => {}
        1 => text.push("and one more comment.".into()),
        more => text.push(format!("and {more} more comments.")),
    }
    text.join("\n")
}

impl Question {
    fn words(&self, name: &str, reason: &str) -> Words {
        let (title, text, first, second) = match self {
            Self::Unsaved => (
                format!("Save the changes to “{name}”?"),
                "Without saving, they are lost.".into(),
                "Save",
                "Don’t save",
            ),
            Self::Caution(Caution::Signed) => (
                format!("“{name}” is digitally signed"),
                "Once it is saved, others may see its signature as no longer valid. A copy leaves \
                 the signed document as it is."
                    .into(),
                "Save a copy…",
                "Save anyway",
            ),
            Self::Caution(Caution::Damaged) => (
                format!("“{name}” is damaged"),
                "Blatt can only save it by writing the whole file anew, which repairs it. A copy \
                 leaves the damaged file as it is."
                    .into(),
                "Repair and save",
                "Save a copy…",
            ),
            Self::Changed(_) => (
                format!("Another program has changed “{name}”"),
                "If you replace the file, what the other program has changed is lost.".into(),
                "Save a copy…",
                "Replace it",
            ),
            Self::Failed => (
                format!("Cannot save “{name}”"),
                format!("{reason} Your changes are still here, and you can save them elsewhere."),
                "Save as…",
                "",
            ),
            Self::Comments(Lost { ids, are_notes }) => (
                match (ids.len(), are_notes) {
                    (1, true) => "Delete this note with the answers to it?".into(),
                    (1, false) => "Delete this marking with its comment?".into(),
                    (count, true) => format!("Delete {count} notes with the answers to them?"),
                    (count, false) => format!("Delete {count} markings with their comments?"),
                },
                format!("{reason}\nCtrl+Z brings it back as long as the file is open."),
                "Delete",
                "",
            ),
        };
        Words {
            title,
            text,
            first,
            second,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn comments_are_quoted_before_they_go() {
        let comments =
            |texts: &[&str]| -> Vec<String> { texts.iter().map(|&text| text.into()).collect() };
        assert_eq!(quoted(&comments(&["Why?\n  Really?"])), "“Why? Really?”");
        let many = quoted(&comments(&["a", "b", "c", "d", "e"]));
        assert_eq!(many, "“a”\n“b”\n“c”\nand 2 more comments.");
        let long = quoted(&["ü".repeat(200)]);
        assert_eq!(long.chars().filter(|c| *c == 'ü').count(), 120);
        assert!(long.ends_with(" …”"));
        for (are_notes, title) in [(false, "its comment"), (true, "the answers to it")] {
            let ids = vec![AnnotationId::New(1)];
            let question = Question::Comments(Lost { ids, are_notes });
            let words = question.words("", "“Why?”");
            assert!(words.title.contains(title) && words.text.starts_with("“Why?”"));
            assert_eq!((words.first, words.second), ("Delete", ""));
        }
    }

    #[test]
    fn every_question_names_the_file() {
        for question in [
            Question::Unsaved,
            Question::Caution(Caution::Signed),
            Question::Caution(Caution::Damaged),
            Question::Changed("a.pdf".into()),
            Question::Failed,
        ] {
            let words = question.words("a.pdf", "The disk is full.");
            assert!(words.title.contains("“a.pdf”"), "{words:?}");
            assert!(!words.first.is_empty() && words.text.ends_with('.'));
            let tells_why = words.text.starts_with("The disk is full. ");
            assert_eq!(tells_why, question == Question::Failed);
        }
    }
}
