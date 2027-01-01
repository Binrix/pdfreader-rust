//! What Blatt remembers between starts.
//!
//! The file holds one `key = value` per line. Every value is optional and
//! checked on its own: a missing, damaged or foreign file only means
//! defaults, never an error.

use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::{fs, io};

use blatt_view::Arrangement;

use crate::SidebarTab;
use crate::marks::{Ink, Inks};
use crate::zoom::ZoomMode;

/// What the sidebar shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Tab {
    Outline,
    /// The default, because every document has pages.
    #[default]
    Thumbnails,
}

impl From<SidebarTab> for Tab {
    fn from(tab: SidebarTab) -> Self {
        match tab {
            SidebarTab::Outline => Self::Outline,
            // Without a search there are no matches to list.
            SidebarTab::Thumbnails | SidebarTab::Matches => Self::Thumbnails,
        }
    }
}

impl From<Tab> for SidebarTab {
    fn from(tab: Tab) -> Self {
        match tab {
            Tab::Outline => Self::Outline,
            Tab::Thumbnails => Self::Thumbnails,
        }
    }
}

/// Remembered window geometry, sidebar, zoom and arrangement of the pages.
///
/// Besides restoring the window, these values let the first page render
/// before the window exists, at the size it is going to have.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Settings {
    /// Window size in logical pixels while not maximized.
    pub window: (f32, f32),
    pub maximized: bool,
    /// Device pixels per logical pixel of the last monitor.
    pub device_scale: f32,
    /// Size of the document view in device pixels.
    pub view: (f64, f64),
    pub zoom: ZoomMode,
    pub arrangement: Arrangement,
    pub sidebar_open: bool,
    pub sidebar_tab: Tab,
    /// Width of the sidebar in logical pixels.
    pub sidebar_width: f32,
    /// The colors to mark text with, and that of notes.
    pub inks: Inks,
    /// Whether Blatt keeps a list of the files opened, and where reading stopped in them.
    pub remembers_files: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            window: (1000.0, 900.0),
            maximized: false,
            device_scale: 1.0,
            view: (1000.0, 845.0),
            zoom: ZoomMode::default(),
            arrangement: Arrangement::default(),
            sidebar_open: false,
            sidebar_tab: Tab::default(),
            sidebar_width: 240.0,
            inks: Inks::default(),
            remembers_files: true,
        }
    }
}

impl Settings {
    /// Reads the settings file, using defaults for everything unreadable.
    pub fn load(path: &Path) -> Self {
        fs::read(path)
            .map(|bytes| Self::parse(&String::from_utf8_lossy(&bytes)))
            .unwrap_or_default()
    }

    /// Writes the settings file, creating its folder if needed.
    ///
    /// # Errors
    ///
    /// Returns an error if the folder or file cannot be written.
    pub fn save(&self, path: &Path) -> io::Result<()> {
        // Nothing in the window changes this, so the file is right if somebody has edited it.
        let settings = Self {
            remembers_files: Self::load(path).remembers_files,
            ..*self
        };
        if let Some(folder) = path.parent() {
            fs::create_dir_all(folder)?;
        }
        // Renaming replaces the file in one step, so a crash cannot leave half of it.
        let partial = path.with_extension("tmp");
        fs::write(&partial, settings.to_text())?;
        fs::rename(&partial, path)
    }

    fn parse(text: &str) -> Self {
        let mut s = Self::default();
        for line in text.lines() {
            let Some((key, value)) = line.split_once('=') else {
                continue;
            };
            let value = value.trim();
            match key.trim() {
                // Any monitor is larger than the lower and smaller than the upper bounds.
                "window" => {
                    if let Some((w, h)) = size(value, 200.0, 16384.0) {
                        s.window = (w as f32, h as f32);
                    }
                }
                "view" => s.view = size(value, 50.0, 65536.0).unwrap_or(s.view),
                "maximized" => s.maximized = value == "true",
                "device-scale" => {
                    if let Some(v) = number(value, 0.5, 8.0) {
                        s.device_scale = v as f32;
                    }
                }
                "zoom" => {
                    s.zoom = match value {
                        "fit-width" => ZoomMode::FitWidth,
                        "fit-page" => ZoomMode::FitPage,
                        _ => number(value, 1.0, 10000.0)
                            .map_or(s.zoom, |v| ZoomMode::nearest(v as f32)),
                    }
                }
                "two-pages" => set_flag(&mut s.arrangement.pairs, value),
                "cover-page" => set_flag(&mut s.arrangement.cover, value),
                "page-by-page" => set_flag(&mut s.arrangement.paged, value),
                "sidebar" => s.sidebar_open = value == "open",
                "sidebar-tab" => {
                    s.sidebar_tab = match value {
                        "outline" => Tab::Outline,
                        "thumbnails" => Tab::Thumbnails,
                        _ => s.sidebar_tab,
                    }
                }
                "sidebar-width" => {
                    if let Some(v) = number(value, 100.0, 2000.0) {
                        s.sidebar_width = v as f32;
                    }
                }
                "highlight-color" => set_ink(&mut s.inks.highlight, value),
                "underline-color" => set_ink(&mut s.inks.underline, value),
                "strikeout-color" => set_ink(&mut s.inks.strike_out, value),
                "note-color" => set_ink(&mut s.inks.note, value),
                "remember-files" => set_flag(&mut s.remembers_files, value),
                _ => {}
            }
        }
        s
    }

    fn to_text(self) -> String {
        let mut out = String::new();
        let zoom = match self.zoom {
            ZoomMode::Percent(p) => p.to_string(),
            ZoomMode::FitWidth => "fit-width".into(),
            ZoomMode::FitPage => "fit-page".into(),
        };
        // Writing to a string cannot fail.
        let _ = writeln!(out, "window = {} x {}", self.window.0, self.window.1);
        let _ = writeln!(out, "maximized = {}", self.maximized);
        let _ = writeln!(out, "device-scale = {}", self.device_scale);
        let _ = writeln!(out, "view = {} x {}", self.view.0, self.view.1);
        let _ = writeln!(out, "zoom = {zoom}");
        let _ = writeln!(out, "two-pages = {}", self.arrangement.pairs);
        let _ = writeln!(out, "cover-page = {}", self.arrangement.cover);
        let _ = writeln!(out, "page-by-page = {}", self.arrangement.paged);
        let sidebar = if self.sidebar_open { "open" } else { "closed" };
        let _ = writeln!(out, "sidebar = {sidebar}");
        let tab = match self.sidebar_tab {
            Tab::Outline => "outline",
            Tab::Thumbnails => "thumbnails",
        };
        let _ = writeln!(out, "sidebar-tab = {tab}");
        let _ = writeln!(out, "sidebar-width = {}", self.sidebar_width);
        for (tool, ink) in [
            ("highlight", self.inks.highlight),
            ("underline", self.inks.underline),
            ("strikeout", self.inks.strike_out),
            ("note", self.inks.note),
        ] {
            let name = ink.name().to_ascii_lowercase();
            let _ = writeln!(out, "{tool}-color = {name}");
        }
        let _ = writeln!(out, "remember-files = {}", self.remembers_files);
        out
    }
}

/// Sets a color to the one of this name, or leaves it if there is none.
fn set_ink(ink: &mut Ink, name: &str) {
    let named = |ink: &Ink| ink.name().eq_ignore_ascii_case(name);
    *ink = Ink::ALL.into_iter().find(named).unwrap_or(*ink);
}

/// Sets a flag to what `value` says, or leaves it if that is neither true nor false.
fn set_flag(flag: &mut bool, value: &str) {
    match value.to_ascii_lowercase().as_str() {
        "true" => *flag = true,
        "false" => *flag = false,
        _ => {}
    }
}

fn number(text: &str, min: f64, max: f64) -> Option<f64> {
    let value: f64 = text.parse().ok()?;
    (min..=max).contains(&value).then_some(value)
}

fn size(text: &str, min: f64, max: f64) -> Option<(f64, f64)> {
    let (width, height) = text.split_once('x')?;
    Some((
        number(width.trim(), min, max)?,
        number(height.trim(), min, max)?,
    ))
}

/// Returns where the settings file belongs on this platform.
///
/// Returns `None` if the environment names no home for it; Blatt then runs
/// with defaults.
pub fn default_path() -> Option<PathBuf> {
    let var = |name| {
        std::env::var_os(name)
            .map(PathBuf::from)
            .filter(|p| p.is_absolute())
    };
    let folder = if cfg!(windows) {
        var("APPDATA")?.join("Blatt")
    } else if cfg!(target_os = "macos") {
        var("HOME")?.join("Library/Application Support/Blatt")
    } else {
        var("XDG_CONFIG_HOME")
            .or_else(|| Some(var("HOME")?.join(".config")))?
            .join("blatt")
    };
    Some(folder.join("settings.txt"))
}

/// Returns where the list of recent files belongs: next to the settings.
pub fn recent_path(settings: &Path) -> PathBuf {
    settings.with_file_name("recent.txt")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn settings_round_trip() {
        for zoom in [
            ZoomMode::Percent(150),
            ZoomMode::FitWidth,
            ZoomMode::FitPage,
        ] {
            let s = Settings {
                window: (1234.4, 777.0),
                maximized: true,
                device_scale: 1.25,
                view: (2560.0, 1289.0),
                zoom,
                arrangement: Arrangement {
                    pairs: zoom == ZoomMode::FitPage,
                    cover: true,
                    paged: zoom == ZoomMode::FitWidth,
                },
                sidebar_open: true,
                sidebar_tab: Tab::Outline,
                sidebar_width: 312.8,
                inks: Inks {
                    highlight: Ink::Blue,
                    underline: Ink::Red,
                    strike_out: Ink::Green,
                    note: Ink::Blue,
                },
                remembers_files: false,
            };
            assert_eq!(Settings::parse(&s.to_text()), s);
        }
    }

    #[test]
    fn garbage_means_defaults() {
        for text in [
            "",
            "\u{0}\u{1}\u{fffd}",
            "=\n==\nzoom",
            "{\"zoom\": 3}",
            "zoom =\nwindow = \nview = x\nmaximized = maybe\ndevice-scale = NaN\nsidebar = 7\nsidebar-tab = x\nsidebar-width = 0\nremember-files = maybe\nhighlight-color = pink\nstrikeout-color =\ntwo-pages = 2\ncover-page =\npage-by-page = yes",
        ] {
            assert_eq!(Settings::parse(text), Settings::default(), "{text:?}");
        }
    }

    #[test]
    fn impossible_values_are_ignored_one_by_one() {
        let text = "window = 0 x 900\nview = 1e99 x 5\ndevice-scale = -1\nzoom = 125";
        let expected = Settings {
            zoom: ZoomMode::Percent(125),
            ..Settings::default()
        };
        assert_eq!(Settings::parse(text), expected);
    }

    #[test]
    fn only_the_file_decides_whether_files_are_remembered() {
        let folder = std::env::temp_dir().join(format!("blatt-remember-{}", std::process::id()));
        let path = folder.join("settings.txt");
        let s = Settings::default();
        s.save(&path).unwrap();
        // Somebody turns it off while Blatt is running.
        let text = fs::read_to_string(&path).unwrap();
        let text = text.replace("remember-files = true", "remember-files = False");
        fs::write(&path, text).unwrap();
        s.save(&path).unwrap();
        assert!(!Settings::load(&path).remembers_files);
        fs::remove_dir_all(&folder).unwrap();
    }

    #[test]
    fn missing_and_unreadable_files_mean_defaults() {
        let folder = std::env::temp_dir().join(format!("blatt-settings-{}", std::process::id()));
        let path = folder.join("settings.txt");
        assert_eq!(Settings::load(&path), Settings::default());

        let s = Settings {
            maximized: true,
            ..Settings::default()
        };
        s.save(&path).unwrap();
        assert_eq!(Settings::load(&path), s);

        fs::write(&path, [0xff, 0xfe, 0x00, 0x9f]).unwrap();
        assert_eq!(Settings::load(&path), Settings::default());
        // A folder in place of the file cannot be read either.
        assert_eq!(Settings::load(&folder), Settings::default());
        fs::remove_dir_all(&folder).unwrap();
    }
}
