//! Printing: its dialog, its progress in the window, and what the user hears at the end.

use std::sync::Arc;

use blatt_print::{Error, Offer};
use blatt_render::CancelToken;
use slint::ComponentHandle;

use super::App;
use super::save::Next;
use crate::document;
use crate::printing::{self, News, PrintError, Sent};

/// Most pages to name that could not be drawn.
const NAMED_PAGES: usize = 10;

/// A job, from the dialog to its last page.
pub struct Printing {
    /// Name of the document, which need not be the one that is open.
    name: String,
    cancel: CancelToken,
    /// What the window shows; `None` as long as the dialog is open.
    status: Option<Status>,
    /// Whether the program ends with the job.
    quits: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Status {
    Starting,
    /// This many of all sides are done.
    Printing {
        done: usize,
        sides: usize,
    },
    Cancelling,
}

impl Status {
    /// Returns the text that the user sees.
    fn text(self) -> String {
        match self {
            Self::Starting => "Waiting for the printer…".into(),
            Self::Printing { done, sides } if done < sides => {
                format!("Printing page {} of {sides}", done + 1)
            }
            Self::Printing { .. } => "Finishing…".into(),
            Self::Cancelling => "Cancelling…".into(),
        }
    }

    /// Returns whether the job can still be given up.
    fn can_cancel(self) -> bool {
        match self {
            Self::Starting => true,
            Self::Printing { done, sides } => done < sides,
            Self::Cancelling => false,
        }
    }

    /// Returns how much is done, from 0 to 1.
    fn share(self) -> f32 {
        match self {
            Self::Printing { done, sides } => done as f32 / sides.max(1) as f32,
            Self::Starting | Self::Cancelling => 0.0,
        }
    }
}

impl App {
    /// Asks for printer and pages, and prints; one document at a time.
    ///
    /// If the document forbids it, the user is told so instead.
    ///
    /// The dialog begins with all pages, or with the one that is being read.
    pub(super) fn print(&mut self, begins_with_current: bool) {
        if let Some(printing) = &self.printing {
            // Behind the dialog there is nothing to say.
            if printing.status.is_some() {
                self.notify("Blatt can print again as soon as this document is done");
            }
            return;
        }
        let (Some(ui), Some(document)) = (self.ui.upgrade(), &self.document) else {
            return;
        };
        let (layout, viewport) = document.layout_and_viewport();
        let name = document::display_name(&document.path);
        let offer = Offer {
            pages: layout.pages().len() as u32,
            current: self.scroller.current_page(layout, viewport).unwrap_or(0),
            begins_with_current,
        };
        let shown = document.edits.snapshot(document.latest.numbered_file());
        let source = Arc::clone(&document.source);
        let (window, outbox) = (ui.window(), self.outbox.clone());
        match printing::start(window, source, shown, name.clone(), offer, outbox) {
            Ok(cancel) => {
                self.printing = Some(Printing {
                    name,
                    cancel,
                    status: None,
                    quits: false,
                });
            }
            Err(e) => self.show_error("Cannot print", &e.to_string()),
        }
    }

    pub(super) fn cancel_printing(&mut self) {
        if let Some(printing) = &mut self.printing {
            printing.cancel.cancel();
            printing.status = Some(Status::Cancelling);
            self.show_printing();
        }
    }

    /// Returns whether the program may end now. If not, it ends by itself with the last page.
    pub(super) fn may_quit(&mut self) -> bool {
        if let Some(printing) = &mut self.printing {
            printing.quits = true;
            self.show_printing();
        }
        self.printing.is_none()
    }

    pub(super) fn printing_goes_on(&mut self, news: News) {
        let Some(printing) = &mut self.printing else {
            return;
        };
        let status = match news {
            News::Chosen => Status::Starting,
            News::Printing { done, sides } => Status::Printing { done, sides },
            News::Ended(result) => return self.printed(result),
        };
        // Until it notices, the job goes on.
        if printing.status != Some(Status::Cancelling) {
            printing.status = Some(status);
            self.show_printing();
        }
    }

    fn printed(&mut self, result: Result<Sent, PrintError>) {
        let Some(printing) = self.printing.take() else {
            return;
        };
        self.show_printing();
        let name = &printing.name;
        match result {
            Err(PrintError::Failed(Error::Cancelled)) => {
                // Closing the dialog, or that of the printer for a file, is an answer, not news.
                if !matches!(printing.status, None | Some(Status::Starting)) {
                    self.notify("Printing was cancelled");
                }
            }
            Err(e @ PrintError::Forbidden) => self.notify(&e.to_string()),
            Err(e) => return self.show_error(&format!("Cannot print “{name}”"), &e.to_string()),
            Ok(sent) if !sent.failed.is_empty() => {
                let title = format!("“{name}” is printed with gaps");
                return self.show_error(&title, &gaps(&sent.failed));
            }
            Ok(Sent { printer, sides, .. }) => {
                let pages = if sides == 1 { "page" } else { "pages" };
                self.notify(&format!("Sent {sides} {pages} to “{printer}”"));
            }
        }
        // Unless there is an error to read. The user can have changed something meanwhile.
        if printing.quits
            && (self.is_given_up(self.openings.latest()) || self.may_leave(Next::Quit))
        {
            let _ = slint::quit_event_loop();
        }
    }

    fn show_printing(&self) {
        let Some(ui) = self.ui.upgrade() else { return };
        let shown = self.printing.as_ref().and_then(|p| Some((p, p.status?)));
        let Some((printing, status)) = shown else {
            return ui.set_print_status("".into());
        };
        ui.set_print_status(status.text().into());
        ui.set_print_share(status.share());
        ui.set_print_name(printing.name.as_str().into());
        ui.set_print_can_cancel(status.can_cancel());
        ui.set_print_quits(printing.quits);
    }
}

/// Tells which pages, counted from 0, are missing on paper.
fn gaps(pages: &[u32]) -> String {
    let named: Vec<String> = pages.iter().map(|page| (page + 1).to_string()).collect();
    match named.as_slice() {
        [page] => format!("Page {page} could not be drawn completely."),
        _ if named.len() > NAMED_PAGES => format!(
            "{} pages could not be drawn completely, the first of them are {}.",
            named.len(),
            named[..NAMED_PAGES].join(", ")
        ),
        [first @ .., last] => format!(
            "Pages {} and {last} could not be drawn completely.",
            first.join(", ")
        ),
        [] => String::new(),
    }
}

#[cfg(test)]
mod tests {
    use blatt_testkit::pdf;

    use super::*;
    use crate::app::headless;
    use crate::document::tests::TempFile;
    use crate::keys::Command;
    use crate::ui::Answer;

    #[test]
    fn the_program_does_not_end_with_the_job_if_something_would_be_lost() {
        let data = pdf::document([("/MediaBox [0 0 200 300]", "")]);
        let file = TempFile::new("leave-printed.pdf", &data);
        let (mut app, ui) = headless::start();
        app.edit_file(&file.0);
        let finish = |app: &mut App| {
            app.printed(Ok(Sent {
                printer: "Printer".into(),
                sides: 1,
                failed: Vec::new(),
            }));
        };
        let write = |app: &mut App, text: &str| {
            app.run(Command::TakeNote);
            app.run(Command::Write);
            app.typed(text);
        };
        let begin = |app: &mut App| {
            app.printing = Some(Printing {
                name: "printed.pdf".into(),
                cancel: CancelToken::new(),
                status: Some(Status::Starting),
                quits: false,
            });
        };
        begin(&mut app);
        assert!(app.may_leave(Next::Quit) && !app.may_quit());
        write(&mut app, "draft");
        finish(&mut app);
        assert!(ui.get_asks_question());

        // Without saving, it ends with the next job, but not with more changes than these.
        begin(&mut app);
        app.answer(Answer::Second);
        assert!(app.printing.as_ref().is_some_and(|printing| printing.quits));
        finish(&mut app);
        assert!(!ui.get_asks_question());
        begin(&mut app);
        assert!(!app.may_leave(Next::Quit));
        app.answer(Answer::Second);
        write(&mut app, "more");
        finish(&mut app);
        assert!(ui.get_asks_question());
    }

    #[test]
    fn the_page_that_is_being_printed_is_named() {
        let status = Status::Printing { done: 2, sides: 12 };
        assert_eq!(status.text(), "Printing page 3 of 12");
        assert!((status.share() - 2.0 / 12.0).abs() < 1e-6);
        assert!(status.can_cancel());
        let last = Status::Printing {
            done: 12,
            sides: 12,
        };
        assert_eq!((last.text().as_str(), last.share()), ("Finishing…", 1.0));
        assert!(!last.can_cancel() && !Status::Cancelling.can_cancel());
        // Nothing divides by zero.
        assert_eq!(Status::Printing { done: 0, sides: 0 }.share(), 0.0);
    }

    #[test]
    fn gaps_are_counted_from_1() {
        assert_eq!(gaps(&[6]), "Page 7 could not be drawn completely.");
        assert_eq!(
            gaps(&[0, 4, 8]),
            "Pages 1, 5 and 9 could not be drawn completely."
        );
        let many: Vec<u32> = (0..300).collect();
        let text = gaps(&many);
        assert!(text.starts_with("300 pages") && text.ends_with("1, 2, 3, 4, 5, 6, 7, 8, 9, 10."));
    }
}
