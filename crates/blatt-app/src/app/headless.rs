//! The whole application without a screen, for tests.

use std::path::Path;
use std::rc::Rc;
use std::thread;
use std::time::{Duration, Instant};

use slint::PlatformError;
use slint::platform::software_renderer::{MinimalSoftwareWindow, RepaintBufferType};
use slint::platform::{self, Platform, WindowAdapter};

use super::{APP, App, connect};
use crate::MainWindow;
use crate::document;
use crate::history::History;
use crate::keys::Command;
use crate::settings::Settings;

const WAIT: Duration = Duration::from_secs(20);

struct NoScreen;

impl Platform for NoScreen {
    fn create_window_adapter(&self) -> Result<Rc<dyn WindowAdapter>, PlatformError> {
        Ok(MinimalSoftwareWindow::new(RepaintBufferType::NewBuffer))
    }
}

/// Starts the application. It works as long as the window is kept, and another one can follow.
pub fn start() -> (App, MainWindow) {
    // Every test has a thread of its own, and that keeps its platform.
    let _ = platform::set_platform(Box::new(NoScreen));
    let (outbox, inbox) = document::channel(|| {});
    let (settings, history) = (Settings::default(), History::new(None));
    let ui = connect::create(settings, history, outbox, inbox, None).unwrap();
    // Nobody else needs it, because there is nobody who could click.
    let app = APP.with(|app| app.borrow_mut().take());
    (app.unwrap(), ui)
}

impl App {
    /// Takes in what the threads have done until something is the case.
    pub fn wait_until(&mut self, what: &str, is_so: impl Fn(&Self) -> bool) {
        let start = Instant::now();
        while !is_so(self) {
            assert!(start.elapsed() < WAIT, "waiting in vain until {what}");
            thread::sleep(Duration::from_millis(1));
            self.receive();
        }
    }

    /// Opens a file with the tools for changing it.
    pub fn edit_file(&mut self, file: &Path) {
        self.open(file.into());
        self.wait_until("it is open", |app| app.shows(file));
        self.run(Command::ToggleEditing);
        self.wait_until("it can be changed", Self::is_editing);
    }

    pub fn shows(&self, file: &Path) -> bool {
        let document = self.document.as_ref();
        document.is_some_and(|document| document.path == file)
    }
}
