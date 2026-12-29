//! Asking for the password of a file that does not open without one.

use super::App;
use crate::document::{self, Locked};

impl App {
    /// Asks for the password of a file, or once more if the last one was wrong.
    pub(super) fn ask_for_password(&mut self, locked: Locked, is_wrong: bool) {
        let Some(ui) = self.ui.upgrade() else { return };
        ui.set_loading("".into());
        ui.set_starting(false);
        ui.set_trying_password(false);
        if is_wrong {
            ui.set_wrong_passwords(ui.get_wrong_passwords() + 1);
        } else {
            ui.set_password_file(document::display_name(&locked.path).into());
            ui.set_password_question(ui.get_password_question() + 1);
            ui.set_wrong_passwords(0);
            // There is room for one dialog, and this one needs an answer.
            ui.set_shows_about(false);
            ui.set_asks_password(true);
        }
        self.openings.wait(locked);
    }

    /// Opens the file that waits for its password; one try at a time.
    pub(super) fn try_password(&mut self, password: &str) {
        let Some((locked, number)) = self.openings.take_locked() else {
            return;
        };
        if let Some(ui) = self.ui.upgrade() {
            ui.set_trying_password(true);
        }
        let spots = self.recent.history().spots();
        let outbox = self.outbox.clone();
        document::unlock(
            locked,
            password,
            number,
            self.expected_view(),
            spots,
            outbox,
        );
    }

    /// Leaves everything as it was before the file was to be opened.
    pub(super) fn cancel_password(&mut self) {
        self.openings.give_up();
        self.close_password_dialog();
    }

    /// Closes the dialog, if it is open, and with it goes what has been typed.
    pub(super) fn close_password_dialog(&self) {
        if let Some(ui) = self.ui.upgrade() {
            ui.set_asks_password(false);
        }
    }
}
