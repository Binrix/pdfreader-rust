//! Asking the user which PDF to open, with the dialog of the system.

use std::io;
use std::path::PathBuf;

use crate::app::with_app;

const TITLE: &str = "Open PDF";
/// Kinds of files to choose from, with their extensions.
const KINDS: [(&str, &str); 2] = [("PDF documents", "pdf"), ("All files", "*")];

fn chosen(path: PathBuf) {
    with_app(|app| app.chosen(path));
}

pub use system::{OpenDialog, show};

#[cfg(windows)]
mod system {
    use super::*;
    pub use blatt_dialog::OpenDialog;

    /// Shows the dialog in front of `window`; the file goes to [`App::chosen`](crate::app::App::chosen).
    pub fn show(window: &slint::Window) -> io::Result<OpenDialog> {
        let patterns = KINDS.map(|(name, extension)| (name, format!("*.{extension}")));
        let filters = patterns.each_ref().map(|(name, p)| (*name, p.as_str()));
        let texts = blatt_dialog::Texts {
            title: TITLE,
            filters: &filters,
        };
        OpenDialog::show(&window.window_handle(), texts, |path| {
            // Fails only when the event loop has ended, and then nobody wants to read.
            let _ = slint::invoke_from_event_loop(move || chosen(path));
        })
    }
}

#[cfg(not(windows))]
mod system {
    use std::cell::Cell;
    use std::rc::Rc;

    use super::*;

    /// A dialog that asks for a file to open.
    pub struct OpenDialog(Rc<Cell<bool>>);

    impl OpenDialog {
        /// Returns whether the user still sees the dialog.
        pub fn is_open(&self) -> bool {
            self.0.get()
        }
    }

    /// Shows the dialog in front of `window`; the file goes to [`App::chosen`](crate::app::App::chosen).
    pub fn show(window: &slint::Window) -> io::Result<OpenDialog> {
        let dialog = rfd::AsyncFileDialog::new()
            .set_parent(&window.window_handle())
            .set_title(TITLE);
        let dialog = KINDS.iter().fold(dialog, |dialog, (name, extension)| {
            dialog.add_filter(*name, &[extension])
        });
        let file = dialog.pick_file();
        let is_open = Rc::new(Cell::new(true));
        let state = Rc::clone(&is_open);
        // The dialog runs on a thread of its own, so the window behind it stays alive.
        slint::spawn_local(async move {
            let file = file.await;
            state.set(false);
            if let Some(file) = file {
                chosen(file.path().to_owned());
            }
        })
        .map_err(io::Error::other)?;
        Ok(OpenDialog(is_open))
    }
}
