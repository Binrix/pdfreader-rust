//! Tells the user when the graphics driver refuses to draw something.
//!
//! FemtoVG builds most shader programs in the frame that first needs them.
//! If the driver rejects one, FemtoVG leaves out what it would have drawn and
//! only logs the error, so without a listener parts of the window would be
//! missing without a word.

use std::sync::atomic::{AtomicBool, Ordering};

use log::{Level, LevelFilter, Log, Metadata, Record};

struct DriverErrors;

/// Whether the user knows already; a driver that rejects one program tends to reject more.
static TOLD: AtomicBool = AtomicBool::new(false);

/// Starts listening for errors of the renderer.
pub fn watch() {
    if log::set_logger(&DriverErrors).is_ok() {
        log::set_max_level(LevelFilter::Error);
    }
}

impl Log for DriverErrors {
    fn enabled(&self, metadata: &Metadata) -> bool {
        metadata.level() == Level::Error && metadata.target().starts_with("femtovg")
    }

    fn log(&self, record: &Record) {
        if !self.enabled(record.metadata()) {
            return;
        }
        eprintln!("blatt: {}", record.args());
        if !TOLD.swap(true, Ordering::Relaxed) {
            tell(&record.args().to_string());
        }
    }

    fn flush(&self) {}
}

/// Shows a dialog of the system, which does not need the renderer.
fn tell(error: &str) {
    // Nobody is there to close it during a scripted run.
    if cfg!(feature = "bench") {
        return;
    }
    let dialog = rfd::AsyncMessageDialog::new()
        .set_level(rfd::MessageLevel::Warning)
        .set_title("Blatt")
        .set_description(format!(
            "The graphics driver reported an error, so parts of the window may be missing. \
             Updating the driver may help. To draw without it, set the environment variable \
             SLINT_BACKEND to winit-software and start Blatt again.\n\n{error}"
        ))
        .show();
    // Errors arrive in the middle of a frame, where a dialog that blocks would draw again.
    let _ = slint::spawn_local(async {
        dialog.await;
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_errors_of_the_renderer_count() {
        let heard = |level, target| {
            DriverErrors.enabled(&Metadata::builder().level(level).target(target).build())
        };
        assert!(heard(Level::Error, "femtovg::renderer::opengl"));
        assert!(!heard(Level::Warn, "femtovg::renderer::opengl"));
        assert!(!heard(Level::Error, "winit::platform_impl"));
    }
}
