//! Asking the user which PDF to open and where to save it, with the dialogs of the system.

use std::io;
use std::path::{Path, PathBuf};

use crate::app::with_app;

const OPEN: &str = "Open PDF";
const SAVE: &str = "Save PDF as";
const PDF: (&str, &str) = ("PDF documents", "pdf");
/// Kinds of files to choose from, with their extensions.
const KINDS: [(&str, &str); 2] = [PDF, ("All files", "*")];

fn chosen(path: PathBuf) {
    with_app(|app| app.chosen(path));
}

fn chosen_target(path: PathBuf) {
    with_app(|app| app.save_to(path));
}

pub use system::{FileDialog, open, save};

#[cfg(windows)]
mod system {
    use super::*;
    pub use blatt_dialog::FileDialog;

    /// Calls `then` on the UI thread.
    fn later(then: fn(PathBuf)) -> impl FnOnce(PathBuf) + Send + 'static {
        move |path| {
            // Fails only when the event loop has ended, and then nobody wants to know.
            let _ = slint::invoke_from_event_loop(move || then(path));
        }
    }

    /// Asks for a file in front of `window`, which goes to
    /// [`App::chosen`](crate::app::App::chosen).
    pub fn open(window: &slint::Window) -> io::Result<FileDialog> {
        let patterns = KINDS.map(|(name, extension)| (name, format!("*.{extension}")));
        let filters = patterns.each_ref().map(|(name, p)| (*name, p.as_str()));
        let texts = blatt_dialog::Texts {
            title: OPEN,
            filters: &filters,
        };
        FileDialog::open(&window.window_handle(), texts, later(chosen))
    }

    /// Asks where to save the document at `path`. The answer goes to
    /// [`App::save_to`](crate::app::App::save_to).
    pub fn save(window: &slint::Window, path: &Path) -> io::Result<FileDialog> {
        let (name, extension) = PDF;
        let texts = blatt_dialog::Texts {
            title: SAVE,
            filters: &[(name, &format!("*.{extension}"))],
        };
        FileDialog::save(&window.window_handle(), texts, path, later(chosen_target))
    }
}

#[cfg(not(windows))]
mod system {
    use std::cell::Cell;
    use std::rc::Rc;

    use rfd::{AsyncFileDialog, FileHandle};

    use super::*;

    /// A dialog that asks for a file.
    pub struct FileDialog(Rc<Cell<bool>>);

    impl FileDialog {
        /// Returns whether the user still sees the dialog.
        pub fn is_open(&self) -> bool {
            self.0.get()
        }

        /// Calls `then` with the `answer` of the user, if there is one.
        fn new(
            answer: impl Future<Output = Option<FileHandle>> + 'static,
            then: fn(PathBuf),
        ) -> io::Result<Self> {
            let is_open = Rc::new(Cell::new(true));
            let state = Rc::clone(&is_open);
            // The dialog runs on a thread of its own, so the window behind it stays alive.
            slint::spawn_local(async move {
                let file = answer.await;
                state.set(false);
                if let Some(file) = file {
                    then(file.path().to_owned());
                }
            })
            .map_err(io::Error::other)?;
            Ok(Self(is_open))
        }
    }

    /// Asks for a file in front of `window`, which goes to
    /// [`App::chosen`](crate::app::App::chosen).
    pub fn open(window: &slint::Window) -> io::Result<FileDialog> {
        let dialog = AsyncFileDialog::new()
            .set_parent(&window.window_handle())
            .set_title(OPEN);
        let dialog = KINDS.iter().fold(dialog, |dialog, (name, extension)| {
            dialog.add_filter(*name, &[extension])
        });
        FileDialog::new(dialog.pick_file(), chosen)
    }

    /// Asks where to save the document at `path`. The answer goes to
    /// [`App::save_to`](crate::app::App::save_to).
    pub fn save(window: &slint::Window, path: &Path) -> io::Result<FileDialog> {
        let name = path.file_name().unwrap_or_default().to_string_lossy();
        let mut dialog = AsyncFileDialog::new()
            .set_parent(&window.window_handle())
            .set_title(SAVE)
            .add_filter(PDF.0, &[PDF.1])
            .set_file_name(name);
        if let Some(folder) = path.parent() {
            dialog = dialog.set_directory(folder);
        }
        FileDialog::new(dialog.save_file(), chosen_target)
    }
}
