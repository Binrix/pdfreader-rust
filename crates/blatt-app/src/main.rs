//! Blatt, a fast and simple PDF reader.
//!
//! ```text
//! blatt [file.pdf]
//! ```
//!
//! Start is a race the first page is supposed to win: it renders in the
//! background for the window size of the last run while the window and its GPU
//! context are still being created, and is part of the very first frame.

// Without this, Windows opens a console next to the window.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod app;
mod backlog;
#[cfg(feature = "bench")]
mod bench;
#[cfg(feature = "pixel-check")]
mod check;
mod document;
mod driver;
mod highlights;
mod keys;
mod labels;
mod list;
mod outline;
mod pixels;
mod rows;
mod scroll;
mod search;
mod settings;
mod sidebar;
mod strips;
mod text;
mod texts;
mod thumbs;
mod tiles;
mod zoom;

use std::process::ExitCode;

use slint::ComponentHandle;

use crate::document::ExpectedView;
use crate::settings::Settings;

#[allow(clippy::all)]
mod ui {
    slint::include_modules!();
}
use ui::{Area, MainWindow, OutlineRow, SidebarTab, ThumbCell};

fn main() -> ExitCode {
    #[cfg(feature = "bench")]
    let (bench, path) = bench::Bench::from_args();
    #[cfg(not(feature = "bench"))]
    let path = std::env::args_os().nth(1).map(std::path::PathBuf::from);

    let settings_path = settings::default_path();
    let settings = settings_path
        .as_deref()
        .map(Settings::load)
        .unwrap_or_default();

    let (outbox, inbox) = document::channel(app::wake);
    if let Some(path) = &path {
        let (width, height) = settings.view;
        let expected = ExpectedView {
            view: app::view(width, height, settings.device_scale),
            zoom: settings.zoom,
        };
        document::open(path.clone(), 0, expected, outbox.clone());
    }

    driver::watch();
    let ui = match app::create(settings, outbox, inbox, path.as_deref()) {
        Ok(ui) => ui,
        Err(e) => {
            return fail(&format!("Blatt cannot create a window: {e}"));
        }
    };
    #[cfg(feature = "bench")]
    let _timer = bench.map(bench::Bench::start);
    #[cfg(feature = "pixel-check")]
    if std::env::args_os().any(|a| a == "--check-pixels") {
        let folder = std::env::temp_dir().join(format!("blatt-pixels-{}", std::process::id()));
        app::with_app(|app| app.check = Some(check::PixelCheck::new(folder)));
    }
    // What was ready before the inbox could wake anyone.
    app::with_app(app::App::receive);

    if let Err(e) = ui.run() {
        return fail(&format!("The window failed: {e}"));
    }
    if let Some(path) = settings_path {
        app::with_app(|app| {
            if let Err(e) = app.settings().save(&path) {
                eprintln!("blatt: cannot save the settings: {e}");
            }
        });
    }
    #[cfg(feature = "pixel-check")]
    {
        let mut right = true;
        app::with_app(|app| right = app.check.as_ref().is_none_or(check::PixelCheck::report));
        if !right {
            return ExitCode::FAILURE;
        }
    }
    ExitCode::SUCCESS
}

/// Reports an error that ends the program.
///
/// Release builds on Windows have no console, so there is a dialog as well;
/// it belongs to the system and needs no window of ours.
fn fail(message: &str) -> ExitCode {
    eprintln!("blatt: {message}");
    // Nobody is there to close it during a scripted run.
    #[cfg(not(feature = "bench"))]
    rfd::MessageDialog::new()
        .set_level(rfd::MessageLevel::Error)
        .set_title("Blatt")
        .set_description(message)
        .show();
    ExitCode::FAILURE
}
