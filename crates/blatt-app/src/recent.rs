//! The files opened lately, and where reading stopped in each of them.
//!
//! They are kept in a file next to the settings, with one block of `key = value` lines per
//! document and the latest document first:
//!
//! ```text
//! file = C:\Users\me\Documents\report.pdf
//! page = 13
//! pages = 142
//! corner = 13, 0, 311.5
//! ```
//!
//! Unknown keys stay, so that an older version does not destroy what a newer one has written.
//! Anything else that cannot be read is left out.

use std::ffi::{OsStr, OsString};
use std::fmt::Write as _;
use std::fs::{self, File};
use std::io::{self, Read as _};
use std::path::{Path, PathBuf};

use blatt_view::PagePoint;

use crate::spot::Spot;

/// How many files are offered to the user.
pub const LISTED: usize = 10;
/// How many files are remembered, with the place where reading stopped.
const REMEMBERED: usize = 200;
/// Largest file that is read to its end, in bytes. Longer ones are not from Blatt.
const MAX_BYTES: u64 = 1 << 20;
/// Most lines per document that are kept without being understood.
const MAX_UNKNOWN: usize = 20;
/// Coordinates beyond this are nonsense, whatever the document.
const MAX_POINTS: f64 = 1e7;

const HEADER: &str = "\
# Files opened with Blatt, the latest first, and where reading stopped:
# the page, and what was in the upper left corner of the view, as page and points on it.
# To turn this off, set `remember-files = false` in settings.txt.
";

/// A document that has been opened before.
#[derive(Debug, Clone, PartialEq)]
pub struct Entry {
    /// Absolute, and as it was given when the document was opened last.
    pub path: PathBuf,
    pub spot: Spot,
    /// How many pages the document had.
    pub pages: u32,
    /// Lines that this version does not understand.
    unknown: Vec<String>,
}

/// Something that has happened to the list.
#[derive(Debug, Clone, PartialEq)]
pub enum Change {
    /// A document has been opened.
    Opened {
        path: PathBuf,
        spot: Spot,
        pages: u32,
    },
    /// The user has read on. This does not bring back a document that has been removed.
    Read {
        path: PathBuf,
        spot: Spot,
    },
    Remove(PathBuf),
    Clear,
}

/// All remembered documents, the one opened last first.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Recent {
    entries: Vec<Entry>,
}

impl Recent {
    /// Reads the file. A missing file is an empty list, and so is a damaged one.
    ///
    /// # Errors
    ///
    /// Returns an error if there is a file that cannot be read now. It must not be replaced
    /// then, because it may well be fine.
    pub fn load(path: &Path) -> io::Result<Self> {
        let file = match File::open(path) {
            Ok(file) => file,
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(Self::default()),
            Err(e) => return Err(e),
        };
        let mut bytes = Vec::new();
        file.take(MAX_BYTES).read_to_end(&mut bytes)?;
        Ok(Self::parse(&String::from_utf8_lossy(&bytes)))
    }

    /// Replaces the file in one step, creating its folder if needed. An empty list leaves none.
    ///
    /// # Errors
    ///
    /// Returns an error if the folder or file cannot be written.
    pub fn save(&self, path: &Path) -> io::Result<()> {
        if self.entries.is_empty() {
            return match fs::remove_file(path) {
                Err(e) if e.kind() != io::ErrorKind::NotFound => Err(e),
                _ => Ok(()),
            };
        }
        if let Some(folder) = path.parent() {
            fs::create_dir_all(folder)?;
        }
        let partial = path.with_extension("tmp");
        fs::write(&partial, self.to_text())?;
        fs::rename(&partial, path)
    }

    /// Returns the documents to offer.
    pub fn listed(&self) -> &[Entry] {
        &self.entries[..self.entries.len().min(LISTED)]
    }

    /// Returns where reading stopped in a document, if that is known.
    pub fn spot(&self, path: &Path) -> Option<Spot> {
        self.find(path).map(|row| self.entries[row].spot)
    }

    fn find(&self, path: &Path) -> Option<usize> {
        let key = key(path);
        self.entries.iter().position(|e| self::key(&e.path) == key)
    }

    /// Carries out a change. Doing so again, or on a newer list, does no harm.
    pub fn apply(&mut self, change: &Change) {
        match change {
            Change::Opened { path, spot, pages } => {
                let old = self.find(path).map(|row| self.entries.remove(row));
                let entry = Entry {
                    path: path.clone(),
                    spot: *spot,
                    pages: *pages,
                    unknown: old.map(|e| e.unknown).unwrap_or_default(),
                };
                self.entries.insert(0, entry);
                self.entries.truncate(REMEMBERED);
            }
            Change::Read { path, spot } => {
                if let Some(row) = self.find(path) {
                    self.entries[row].spot = *spot;
                }
            }
            Change::Remove(path) => {
                let key = key(path);
                self.entries.retain(|e| self::key(&e.path) != key);
            }
            Change::Clear => self.entries.clear(),
        }
    }

    fn parse(text: &str) -> Self {
        let mut entries: Vec<Entry> = Vec::new();
        // Lines before the first file, and after one that makes no sense, belong to nobody.
        let mut is_open = false;
        for line in text.trim_start_matches('\u{feff}').lines() {
            let Some((key, value)) = line.split_once('=') else {
                continue;
            };
            let key = key.trim();
            if key.starts_with('#') {
                continue;
            }
            if key == "file" {
                let path = decode(value.strip_prefix(' ').unwrap_or(value));
                is_open = path.is_absolute() && entries.len() < REMEMBERED;
                if is_open {
                    entries.push(Entry {
                        path,
                        spot: Spot {
                            page: 0,
                            corner: None,
                        },
                        pages: 0,
                        unknown: Vec::new(),
                    });
                }
                continue;
            }
            let Some(entry) = entries.last_mut().filter(|_| is_open) else {
                continue;
            };
            let value = value.trim();
            match key {
                "page" => entry.spot.page = page(value).unwrap_or(0),
                "pages" => entry.pages = value.parse().unwrap_or(0),
                "corner" => entry.spot.corner = corner(value),
                _ if entry.unknown.len() < MAX_UNKNOWN => entry.unknown.push(line.into()),
                _ => {}
            }
        }
        for Entry { spot, .. } in &mut entries {
            spot.corner = spot.corner.filter(|corner| corner.page <= spot.page);
        }
        Self { entries }
    }

    fn to_text(&self) -> String {
        let mut out = String::from(HEADER);
        for entry in &self.entries {
            // Writing to a string cannot fail.
            let _ = writeln!(out, "\nfile = {}", encode(entry.path.as_os_str()));
            let _ = writeln!(out, "page = {}", entry.spot.page + 1);
            let _ = writeln!(out, "pages = {}", entry.pages);
            if let Some(PagePoint { page, x, y }) = entry.spot.corner {
                // Fine enough for the same pixel at the largest zoom.
                let [x, y] = [x, y].map(|v| (v * 1000.0).round() / 1000.0);
                let _ = writeln!(out, "corner = {}, {x}, {y}", page + 1);
            }
            for line in &entry.unknown {
                let _ = writeln!(out, "{line}");
            }
        }
        out
    }
}

/// Reads a page number that counts from 1.
fn page(text: &str) -> Option<u32> {
    text.parse::<u32>().ok()?.checked_sub(1)
}

fn corner(text: &str) -> Option<PagePoint> {
    let mut parts = text.split(',').map(str::trim);
    let page = page(parts.next()?)?;
    let mut number = || {
        let value: f64 = parts.next()?.parse().ok()?;
        (value.abs() <= MAX_POINTS).then_some(value)
    };
    Some(PagePoint {
        page,
        x: number()?,
        y: number()?,
    })
}

/// Returns an absolute path to a file, without asking the disk about it.
pub fn absolute(path: &Path) -> PathBuf {
    std::path::absolute(path).unwrap_or_else(|_| path.into())
}

/// Returns the folder of a file as shown to the user.
pub fn folder(path: &Path) -> String {
    let folder = path.parent().unwrap_or(Path::new(""));
    without_prefix(&folder.to_string_lossy())
}

/// Returns whether both paths name the same file, as far as their text tells.
pub fn is_same(a: &Path, b: &Path) -> bool {
    key(a) == key(b)
}

/// Returns what is equal for all ways to write the path of a file.
fn key(path: &Path) -> String {
    let text = without_prefix(&encode(path.as_os_str()));
    if cfg!(windows) {
        text.chars().map(uppercase).collect()
    } else {
        text
    }
}

/// Removes the prefix that lets Windows programs open very long paths.
fn without_prefix(path: &str) -> String {
    if !cfg!(windows) {
        return path.into();
    }
    match path.strip_prefix(r"\\?\") {
        Some(rest) => match rest.get(..4) {
            Some(unc) if unc.eq_ignore_ascii_case(r"UNC\") => format!(r"\\{}", &rest[4..]),
            _ => rest.into(),
        },
        None => path.into(),
    }
}

/// Returns the uppercase of a character the way file systems of Windows see it: a single
/// character, so that “ß” is not “SS”, and never a plain letter for a special one.
fn uppercase(c: char) -> char {
    let mut upper = c.to_uppercase();
    match (upper.next(), upper.next()) {
        (Some(u), None) if c.is_ascii() || !u.is_ascii() => u,
        _ => c,
    }
}

/// Writes a path as one line of text that [`decode`] turns back into exactly the same path.
///
/// What is no text, such as half a character, or would break the line becomes its number,
/// as in `%{A}`.
fn encode(path: &OsStr) -> String {
    let mut out = String::new();
    let escape = |out: &mut String, unit: u32| {
        // Writing to a string cannot fail.
        let _ = write!(out, "%{{{unit:X}}}");
    };
    let mut units = units(path).into_iter().peekable();
    while let Some(unit) = units.next() {
        match unit {
            Ok('%') if units.peek() == Some(&Ok('{')) => escape(&mut out, u32::from('%')),
            Ok(c) if c.is_ascii_control() => escape(&mut out, u32::from(c)),
            Ok(c) => out.push(c),
            Err(unit) => escape(&mut out, unit),
        }
    }
    out
}

/// Reads what [`encode`] has written.
fn decode(text: &str) -> PathBuf {
    let mut out = OsString::new();
    let mut rest = text;
    while let Some(start) = rest.find("%{") {
        let (before, escaped) = rest.split_at(start);
        out.push(before);
        let unit = escaped[2..].split_once('}').and_then(|(number, after)| {
            let unit = u32::from_str_radix(number, 16).ok()?;
            Some((from_unit(unit)?, after))
        });
        match unit {
            Some((unit, after)) => {
                out.push(unit);
                rest = after;
            }
            None => {
                out.push("%{");
                rest = &escaped[2..];
            }
        }
    }
    out.push(rest);
    out.into()
}

/// Splits a path into its characters, and the numbers of what is none.
#[cfg(windows)]
fn units(path: &OsStr) -> Vec<Result<char, u32>> {
    use std::os::windows::ffi::OsStrExt as _;
    char::decode_utf16(path.encode_wide())
        .map(|c| c.map_err(|e| e.unpaired_surrogate().into()))
        .collect()
}

#[cfg(windows)]
fn from_unit(unit: u32) -> Option<OsString> {
    use std::os::windows::ffi::OsStringExt as _;
    Some(OsString::from_wide(&[u16::try_from(unit).ok()?]))
}

/// Splits a path into its characters, and the numbers of what is none.
#[cfg(unix)]
fn units(path: &OsStr) -> Vec<Result<char, u32>> {
    use std::os::unix::ffi::OsStrExt as _;
    let mut out = Vec::new();
    for chunk in path.as_bytes().utf8_chunks() {
        out.extend(chunk.valid().chars().map(Ok));
        out.extend(chunk.invalid().iter().map(|&byte| Err(byte.into())));
    }
    out
}

#[cfg(unix)]
fn from_unit(unit: u32) -> Option<OsString> {
    use std::os::unix::ffi::OsStringExt as _;
    Some(OsString::from_vec(vec![u8::try_from(unit).ok()?]))
}

#[cfg(test)]
mod tests {
    use super::*;

    const ROOT: &str = if cfg!(windows) { r"C:\" } else { "/" };

    fn file(name: &str) -> PathBuf {
        Path::new(ROOT).join(name)
    }

    fn on(page: u32) -> Spot {
        Spot { page, corner: None }
    }

    fn opened(name: &str, page: u32) -> Change {
        Change::Opened {
            path: file(name),
            spot: on(page),
            pages: 500,
        }
    }

    fn recent(changes: &[Change]) -> Recent {
        let mut recent = Recent::default();
        changes.iter().for_each(|change| recent.apply(change));
        recent
    }

    fn names(recent: &Recent) -> Vec<String> {
        let name = |e: &Entry| e.path.file_name().unwrap().to_string_lossy().into_owned();
        recent.entries.iter().map(name).collect()
    }

    #[test]
    fn the_file_round_trips() {
        let mut recent = recent(&[
            opened("a.pdf", 0),
            opened("Übersicht = 100%.pdf", 12),
            opened("%{41} 日本 .pdf", 3),
        ]);
        recent.entries[1].spot.corner = Some(PagePoint {
            page: 11,
            x: -12.5,
            y: 811.123,
        });
        let text = recent.to_text();
        assert!(text.contains(
            "Übersicht = 100%.pdf\npage = 13\npages = 500\ncorner = 12, -12.5, 811.123\n"
        ));
        assert_eq!(Recent::parse(&text), recent);
        assert_eq!(Recent::parse(&text.replace('\n', "\r\n")), recent);
        assert_eq!(Recent::parse(&format!("\u{feff}{text}")), recent);
    }

    #[test]
    fn what_a_newer_version_has_written_stays() {
        let text = format!(
            "future = 1\nfile = {ROOT}a.pdf\npage = 3\nrotation = 90\n\nfile = {ROOT}b.pdf\nzoom = fit\n"
        );
        let mut recent = Recent::parse(&text);
        recent.apply(&opened("b.pdf", 7));
        let text = recent.to_text();
        assert!(text.contains("b.pdf\npage = 8\npages = 500\nzoom = fit\n"));
        assert!(text.contains("a.pdf\npage = 3\npages = 0\nrotation = 90\n"));
    }

    #[test]
    fn garbage_is_left_out_piece_by_piece() {
        for text in [
            "",
            "\u{0}\u{fffd}",
            "=\n==\nfile",
            "file =\nfile = relative.pdf\npage = 3",
            "{\"file\": 3}",
        ] {
            assert_eq!(Recent::parse(text), Recent::default(), "{text:?}");
        }
        let text = format!(
            "file = {ROOT}a.pdf\npage = -1\npages = x\ncorner = 1, NaN, inf\n\
             file = {ROOT}b.pdf\npage = 4\ncorner = 9, 0, 0\n\
             file = {ROOT}c.pdf\npage = 4\ncorner = 4, 1e300, 0\n"
        );
        let spots: Vec<Spot> = Recent::parse(&text)
            .entries
            .iter()
            .map(|e| e.spot)
            .collect();
        assert_eq!(spots, [on(0), on(3), on(3)]);
    }

    #[test]
    fn the_latest_comes_first_and_only_once() {
        let mut recent = recent(&[opened("a.pdf", 1), opened("b.pdf", 2), opened("a.pdf", 3)]);
        assert_eq!(names(&recent), ["a.pdf", "b.pdf"]);
        assert_eq!(recent.spot(&file("a.pdf")), Some(on(3)));
        // Reading on does not change the order.
        recent.apply(&Change::Read {
            path: file("b.pdf"),
            spot: on(9),
        });
        assert_eq!(names(&recent), ["a.pdf", "b.pdf"]);
        assert_eq!(recent.spot(&file("b.pdf")), Some(on(9)));
    }

    #[test]
    fn removed_documents_do_not_come_back_by_reading_on() {
        let read = Change::Read {
            path: file("a.pdf"),
            spot: on(5),
        };
        let mut recent = recent(&[opened("a.pdf", 1), opened("b.pdf", 1)]);
        recent.apply(&Change::Remove(file("a.pdf")));
        recent.apply(&read);
        assert_eq!(names(&recent), ["b.pdf"]);
        recent.apply(&Change::Clear);
        recent.apply(&read);
        assert_eq!(recent, Recent::default());
    }

    #[test]
    fn the_list_is_limited() {
        let changes: Vec<Change> = (0..1000).map(|i| opened(&format!("{i}.pdf"), i)).collect();
        let recent = recent(&changes);
        assert_eq!(recent.entries.len(), REMEMBERED);
        assert_eq!(recent.listed().len(), LISTED);
        assert_eq!(recent.listed()[0].path, file("999.pdf"));
        let twice = format!("{0}{0}", recent.to_text());
        assert_eq!(Recent::parse(&twice).entries.len(), REMEMBERED);
    }

    #[cfg(windows)]
    #[test]
    fn a_file_has_many_names_on_windows() {
        let same = |a: &str, b: &str| is_same(&absolute(Path::new(a)), &absolute(Path::new(b)));
        assert!(same(r"C:\Docs\Größe Ä.pdf", r"c:/docs/x/../GRÖßE ä.PDF"));
        assert!(same(r"\\?\C:\Docs\a.pdf", r"C:\docs\A.pdf"));
        assert!(same(r"\\?\UNC\Server\share\a.pdf", r"\\server\share\a.pdf"));
        assert!(!same(r"C:\Straße.pdf", r"C:\STRASSE.pdf"));
        assert!(!same(r"C:\ı.pdf", r"C:\I.pdf"));
        assert_eq!(folder(Path::new(r"\\?\C:\Docs\a.pdf")), r"C:\Docs");
        assert_eq!(folder(Path::new(r"\\?\UNC\s\t\a.pdf")), r"\\s\t\");
    }

    #[cfg(windows)]
    #[test]
    fn a_path_that_is_no_text_round_trips() {
        use std::os::windows::ffi::OsStringExt as _;
        let mut wide: Vec<u16> = r"C:\a%{".encode_utf16().collect();
        wide.extend([0xD800, 0x41, 0xDC01, 0x7D]);
        let path = PathBuf::from(OsString::from_wide(&wide));
        let text = encode(path.as_os_str());
        assert_eq!(text, r"C:\a%{25}{%{D800}A%{DC01}}");
        assert_eq!(decode(&text), path);
        // Two different halves of characters are two files.
        wide[6] = 0xD801;
        assert!(!is_same(&path, Path::new(&OsString::from_wide(&wide))));
    }

    #[test]
    fn broken_escapes_stay_as_they_are() {
        for text in ["a%{", "%{}b", "%{XY}", "%{110000}", "100%", "%{41"] {
            assert_eq!(decode(text), Path::new(text), "{text}");
        }
    }

    #[test]
    fn missing_files_are_empty_and_unreadable_ones_an_error() {
        let folder = std::env::temp_dir().join(format!("blatt-recent-{}", std::process::id()));
        let path = folder.join("recent.txt");
        assert_eq!(Recent::load(&path).unwrap(), Recent::default());
        let list = recent(&[opened("a.pdf", 1)]);
        list.save(&path).unwrap();
        assert_eq!(Recent::load(&path).unwrap(), list);
        // Replacing it with an empty list leaves nothing behind.
        Recent::default().save(&path).unwrap();
        assert!(!path.exists());
        Recent::default().save(&path).unwrap();
        assert!(Recent::load(&folder).is_err());
        fs::write(&path, [0xff, 0xfe, 0x00, 0x9f]).unwrap();
        assert_eq!(Recent::load(&path).unwrap(), Recent::default());
        fs::remove_dir_all(&folder).unwrap();
    }
}
