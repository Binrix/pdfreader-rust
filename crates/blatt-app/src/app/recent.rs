//! The files opened lately, and noting where the user is in the open one.

use std::path::Path;
use std::time::Duration;

use blatt_view::Rect;
use slint::{Timer, TimerMode};

use super::{App, with_app};
use crate::document;
use crate::history::History;
use crate::recent::{self, Change, Entry};
use crate::rows;
use crate::scroll::Scroller;
use crate::spot::Spot;
use crate::ui::RecentFile;

/// How often the place in the document is noted while the user moves around, so that a
/// crash loses little.
const INTERVAL: Duration = Duration::from_secs(60);
/// Most characters of a file name in the menu.
const MENU_NAME: usize = 48;

/// Everything about files that were open before.
pub struct RecentFiles {
    history: History,
    /// What the window offers.
    list: Vec<Entry>,
    model: std::rc::Rc<slint::VecModel<RecentFile>>,
    /// The place in the open document that has been noted last, and the view at that time.
    noted: Option<Spot>,
    seen: Rect,
    timer: Timer,
    /// The view after going to where reading had stopped.
    resumed: Option<Rect>,
}

impl RecentFiles {
    /// Creates the model and hands it to the window.
    pub fn new(ui: &crate::MainWindow, history: History) -> Self {
        let model = std::rc::Rc::<slint::VecModel<RecentFile>>::default();
        ui.set_recent_files(model.clone().into());
        Self {
            history,
            list: Vec::new(),
            model,
            noted: None,
            seen: Rect::default(),
            timer: Timer::default(),
            resumed: None,
        }
    }

    pub fn history(&self) -> &History {
        &self.history
    }

    /// Writes what is left to write.
    pub fn finish(&mut self) {
        self.history.finish();
    }
}

impl App {
    /// Shows the list, which has been read or has changed.
    pub(super) fn show_recent(&mut self, list: Vec<Entry>) {
        let names: Vec<String> = list
            .iter()
            .map(|e| document::display_name(&e.path))
            .collect();
        let files: Vec<RecentFile> = list
            .iter()
            .zip(&names)
            .map(|(entry, name)| {
                let folder = recent::folder(&entry.path);
                let is_unique = names.iter().filter(|other| *other == name).count() == 1;
                let short = shortened(name, MENU_NAME);
                let title = if is_unique {
                    short
                } else {
                    format!("{short} – {}", shortened(&folder, MENU_NAME))
                };
                RecentFile {
                    menu_title: menu_text(&title).into(),
                    name: name.into(),
                    folder: folder.into(),
                    page: entry.spot.page as i32 + 1,
                    pages: entry.pages as i32,
                }
            })
            .collect();
        rows::replace(&self.recent.model, &files);
        self.recent.list = list;
        self.show_whether_removable();
    }

    pub(super) fn open_recent(&mut self, row: usize) {
        if let Some(entry) = self.recent.list.get(row) {
            self.open(entry.path.clone());
        }
    }

    pub(super) fn remove_recent(&mut self, row: usize) {
        if let Some(entry) = self.recent.list.get(row) {
            self.recent.history.note(Change::Remove(entry.path.clone()));
        }
    }

    pub(super) fn clear_recent(&mut self) {
        self.recent.history.note(Change::Clear);
        if self.document.is_some() {
            // Nothing else in the window tells.
            self.notify("The list of recent files is empty now");
        }
    }

    /// Removes the file from the list that could not be opened.
    pub(super) fn remove_failed(&mut self) {
        if let Some(path) = self.failed.take() {
            self.recent.history.note(Change::Remove(path));
        }
        self.show_error("", "");
    }

    /// Offers to remove the file that could not be opened if it is in the list.
    pub(super) fn show_whether_removable(&self) {
        let is_listed = |path: &Path| {
            let list = &self.recent.list;
            list.iter().any(|e| recent::is_same(&e.path, path))
        };
        if let Some(ui) = self.ui.upgrade() {
            ui.set_error_removable(self.failed.as_deref().is_some_and(is_listed));
        }
    }

    /// Gives the document the size of the view.
    ///
    /// Until the user moves, the place where reading had stopped stays in the corner of the
    /// view: a window can take a while to get its size.
    pub(super) fn fit_or_resume(&mut self) {
        let viewport = self.document.as_ref().map(|d| d.viewer.viewport());
        if viewport.is_some() && viewport == self.recent.resumed {
            self.resume();
        } else {
            self.fit_view();
        }
    }

    /// Gives the document the size of the view, at the place where reading had stopped.
    pub(super) fn resume(&mut self) {
        self.recent.resumed = None;
        let Some(document) = &self.document else {
            return;
        };
        let Some(spot) = document.spot else {
            return self.fit_view();
        };
        // Makes its page the current one, whose size can decide about the zoom.
        let (layout, viewport) = document.layout_and_viewport();
        self.scroller.go_to_page(layout, viewport, spot.page);
        self.fit_view();
        if let Some(document) = &mut self.document {
            let (layout, viewport) = document.layout_and_viewport();
            if let Some(moved) = self.scroller.resume(layout, viewport, spot) {
                let plan = document.viewer.set_viewport(moved);
                document.render(plan);
            }
            self.recent.resumed = Some(document.viewer.viewport());
        }
    }

    /// Stays where the user is from now on, although they have not moved since the document was
    /// opened: its pages have changed.
    pub(super) fn forget_resuming(&mut self) {
        self.recent.resumed = None;
    }

    /// Notes that the document is open, and where the user is in it.
    pub(super) fn note_opened(&mut self) {
        let Some(document) = &self.document else {
            return;
        };
        let (layout, viewport) = document.layout_and_viewport();
        let Some(spot) = self.scroller.spot(layout, viewport) else {
            return;
        };
        let spot = document.edits.spot_on_disk(spot);
        self.recent.history.note(Change::Opened {
            path: document.path.clone(),
            spot,
            pages: document.edits.on_disk().len() as u32,
        });
        self.recent.noted = Some(spot);
        self.recent.seen = viewport;
        self.recent.timer.stop();
    }

    /// Notes where the user is, unless that is known already.
    pub(super) fn note_spot(&mut self) {
        let Some(document) = &self.document else {
            return;
        };
        let (layout, viewport) = document.layout_and_viewport();
        self.recent.seen = viewport;
        let spot = Scroller::spot(&self.scroller, layout, viewport);
        let spot = spot.map(|spot| document.edits.spot_on_disk(spot));
        if let Some(spot) = spot.filter(|_| spot != self.recent.noted) {
            self.recent.noted = Some(spot);
            self.recent.history.note(Change::Read {
                path: document.path.clone(),
                spot,
            });
        }
    }

    /// Notes the place later on if the view has moved since the last time.
    pub(super) fn watch_spot(&self) {
        let recent = &self.recent;
        if let Some(document) = &self.document
            && document.viewer.viewport() != recent.seen
            && !recent.timer.running()
        {
            recent.timer.start(TimerMode::SingleShot, INTERVAL, || {
                with_app(App::note_spot);
            });
        }
    }

    /// Notes the place and writes what is left to write, because the program ends.
    pub fn finish(&mut self) {
        self.note_spot();
        self.recent.finish();
    }
}

/// Returns a text that a menu shows as it is.
///
/// Menus of Windows and macOS take a single “&” for the mark of a shortcut and hide it.
fn menu_text(text: &str) -> String {
    if cfg!(any(windows, target_os = "macos")) {
        text.replace('&', "&&")
    } else {
        text.into()
    }
}

/// Leaves out the middle of a text that is longer than `most` characters.
fn shortened(text: &str, most: usize) -> String {
    let count = text.chars().count();
    if count <= most {
        return text.into();
    }
    let start = most / 2;
    let end = count - (most - start - 1);
    let head: String = text.chars().take(start).collect();
    let tail: String = text.chars().skip(end).collect();
    format!("{head}…{tail}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn long_names_keep_their_ends() {
        assert_eq!(shortened("Übersicht.pdf", 13), "Übersicht.pdf");
        assert_eq!(shortened("Übersicht 2026.pdf", 11), "Übers…6.pdf");
        let long = "ä".repeat(300);
        assert_eq!(shortened(&long, MENU_NAME).chars().count(), MENU_NAME);
    }
}
