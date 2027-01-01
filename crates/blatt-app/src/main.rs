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

mod address;
mod app;
mod backlog;
#[cfg(feature = "bench")]
mod bench;
#[cfg(feature = "pixel-check")]
mod check;
mod copy;
mod counts;
mod document;
mod driver;
mod edge_scroll;
mod edits;
mod field_pictures;
mod fields;
mod file_dialog;
mod highlights;
mod history;
mod keys;
mod labels;
mod licenses;
mod links;
mod list;
mod marking;
mod marks;
mod match_list;
mod match_texts;
mod near_pages;
mod openings;
mod outline;
mod page_map;
mod page_set;
mod page_texts;
mod page_turns;
mod pixels;
#[cfg(windows)]
mod printing;
mod recent;
mod requests;
mod rows;
mod saving;
mod scroll;
mod search;
mod selection;
mod settings;
mod sidebar;
mod snippet;
mod spot;
mod strips;
mod text;
mod texts;
mod thumbs;
mod tiles;
mod touch;
mod trail;
mod turns;
mod versions;
mod zoom;

use std::process::ExitCode;

use slint::ComponentHandle;

use crate::document::ExpectedView;
use crate::history::History;
use crate::settings::Settings;

#[allow(clippy::all)]
mod ui {
    slint::include_modules!();
}
use ui::{
    Action, Area, FieldKind, FieldSpot, MainWindow, MarkSet, MarkTool, MatchRow, OutlineRow,
    PointedAt, Remark, SidebarTab, Swatch, ThumbCell,
};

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
    // Measurements must not change what the user finds at the next start.
    #[cfg(feature = "bench")]
    let writes = bench.is_none();
    #[cfg(not(feature = "bench"))]
    let writes = true;
    let recent_path = settings_path.as_deref().map(settings::recent_path);
    let mut history = History::new(recent_path.clone().filter(|_| settings.remembers_files));

    let (outbox, inbox) = document::channel(app::wake);
    if let Some(path) = &path {
        let (width, height) = settings.view;
        let expected = ExpectedView {
            view: app::view(width, height, settings.device_scale),
            zoom: settings.zoom,
            arrangement: settings.arrangement,
        };
        document::open(path.clone(), 0, expected, history.spots(), outbox.clone());
    }
    // Only now, because nothing may delay the document.
    history.start(outbox.clone(), writes);
    if let Some(path) = recent_path.filter(|_| writes && !settings.remembers_files) {
        history::forget(path);
    }

    driver::watch();
    let ui = match app::create(settings, history, outbox, inbox, path.as_deref()) {
        Ok(ui) => ui,
        Err(e) => {
            return fail(&format!("Blatt cannot create a window: {e}"));
        }
    };
    #[cfg(feature = "pixel-check")]
    let checking = bench.as_ref().is_some_and(|bench| bench.checks_pixels);
    #[cfg(feature = "pixel-check")]
    if checking {
        check::install();
    }
    #[cfg(feature = "bench")]
    let _timer = bench.map(bench::Bench::start);
    // What was ready before the inbox could wake anyone.
    app::with_app(app::App::receive);

    if let Err(e) = ui.run() {
        return fail(&format!("The window failed: {e}"));
    }
    app::with_app(|app| {
        if let Some(path) = settings_path.filter(|_| writes)
            && let Err(e) = app.settings().save(&path)
        {
            eprintln!("blatt: cannot save the settings: {e}");
        }
        app.finish();
    });
    #[cfg(feature = "pixel-check")]
    if checking && !check::passed() {
        return ExitCode::FAILURE;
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
