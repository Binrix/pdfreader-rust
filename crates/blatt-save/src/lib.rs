//! Saves a file so that there is a whole one at any moment: as it was, or as it is to be.
//!
//! [`save`] writes everything into a second file beside the first one, waits until it is on the
//! disk, and then puts it in the place of the first one in a single step. Whatever goes wrong
//! before that, be it a full disk or a power cut, leaves the old file as it was.
//!
//! It also notices if another program has changed the file meanwhile, see [`Stamp`].

mod attributes;

use std::fmt;
use std::fs::{self, File, Metadata, OpenOptions};
use std::io::{self, Read as _, Write as _};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};
use std::thread;
use std::time::{Duration, Instant, SystemTime};

/// How long to try to replace a file, and how long to wait in between.
///
/// Virus scanners and programs that copy files to the cloud look at new files at once, and
/// Windows lets nobody replace a file while somebody has it open.
const PATIENCE: (Duration, Duration) = (Duration::from_secs(1), Duration::from_millis(20));

/// What a file was like at one moment, to notice later that it is another one.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Stamp {
    len: u64,
    /// `None` if the system does not know it.
    modified: Option<SystemTime>,
}

impl Stamp {
    fn of(metadata: &Metadata) -> Self {
        Self {
            len: metadata.len(),
            modified: metadata.modified().ok(),
        }
    }
}

/// Reads a whole file, and what it was like.
///
/// # Errors
///
/// Returns the error of the system if the file cannot be read.
pub fn read(path: &Path) -> io::Result<(Vec<u8>, Stamp)> {
    let mut file = File::open(path)?;
    // Taken first: a change while reading then counts as one from later on.
    let stamp = Stamp::of(&file.metadata()?);
    let mut data = Vec::with_capacity(usize::try_from(stamp.len).unwrap_or_default());
    file.read_to_end(&mut data)?;
    Ok((data, stamp))
}

/// Why a file has not been saved. It is as it was.
#[derive(Debug)]
#[non_exhaustive]
pub enum SaveError {
    /// Another program has changed the file.
    Changed,
    /// The file or its folder must not be written to.
    Protected,
    /// Another program has the file open and does not share it.
    InUse,
    /// There is not enough space left.
    Full,
    /// The folder does not exist, for example because a drive has been removed.
    NoFolder,
    /// Any other error of the system.
    Failed(io::Error),
}

impl fmt::Display for SaveError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Changed => f.write_str("Another program has changed the file."),
            Self::Protected => {
                f.write_str("The file is write-protected, or you may not write to its folder.")
            }
            Self::InUse => f.write_str("Another program has the file open."),
            Self::Full => f.write_str("There is not enough space on the disk."),
            Self::NoFolder => f.write_str("The folder of the file is not there."),
            Self::Failed(e) => write!(f, "The file cannot be written: {e}"),
        }
    }
}

impl std::error::Error for SaveError {}

impl From<io::Error> for SaveError {
    fn from(e: io::Error) -> Self {
        /// Two errors of Windows that have no kind of their own.
        const SHARING_VIOLATION: i32 = 32;
        const LOCK_VIOLATION: i32 = 33;

        match e.kind() {
            _ if cfg!(windows)
                && matches!(e.raw_os_error(), Some(SHARING_VIOLATION | LOCK_VIOLATION)) =>
            {
                Self::InUse
            }
            io::ErrorKind::ResourceBusy | io::ErrorKind::ExecutableFileBusy => Self::InUse,
            io::ErrorKind::PermissionDenied | io::ErrorKind::ReadOnlyFilesystem => Self::Protected,
            io::ErrorKind::StorageFull | io::ErrorKind::QuotaExceeded => Self::Full,
            io::ErrorKind::NotFound | io::ErrorKind::NotADirectory => Self::NoFolder,
            _ => Self::Failed(e),
        }
    }
}

/// Writes `data` to the file at `path`, whether there is one or not, and returns what it is like
/// afterwards.
///
/// With `expected`, a file that is there has to be the one that this stamp is from. Without it,
/// any file is replaced: the user has been asked.
///
/// The new file keeps the permissions of the old one, and under Windows also its attributes, its
/// date of creation and the note that it is from the internet. If `path` is a link to a file,
/// that file is replaced and not the link.
///
/// # Errors
///
/// Returns an error if the file could not be replaced. The old one is as it was then, and nothing
/// is left of the new one.
///
/// # Examples
///
/// ```
/// let path = std::env::temp_dir().join(format!("blatt-save-{}.txt", std::process::id()));
/// let first = blatt_save::save(&path, b"one", None)?;
/// let second = blatt_save::save(&path, b"three", Some(first))?;
///
/// // It is no longer the file that the first stamp is from.
/// assert!(blatt_save::save(&path, b"four", Some(first)).is_err());
/// assert_eq!(blatt_save::read(&path).unwrap(), (b"three".to_vec(), second));
/// # std::fs::remove_file(&path).unwrap();
/// # Ok::<(), blatt_save::SaveError>(())
/// ```
pub fn save(path: &Path, data: &[u8], expected: Option<Stamp>) -> Result<Stamp, SaveError> {
    save_with(path, expected, |file| file.write_all(data))
}

/// Does what [`save`] does with what `write` writes.
fn save_with(
    path: &Path,
    expected: Option<Stamp>,
    write: impl FnOnce(&mut File) -> io::Result<()>,
) -> Result<Stamp, SaveError> {
    // Where a link leads. A file that is not there yet is no link.
    let path = &fs::canonicalize(path).unwrap_or_else(|_| path.to_owned());
    let old = existing(path, expected)?;
    if let Some(old) = &old {
        if !old.is_file() {
            return Err(SaveError::Protected);
        }
        // Replacing it would even work without the permission to write to it on some systems.
        OpenOptions::new().write(true).open(path)?;
    }
    let mut new = Beside::create(path, old.as_ref())?;
    write(&mut new.file)?;
    if let Some(old) = &old {
        attributes::copy(path, old, &new.path, &new.file);
    }
    // Otherwise, a power cut could leave the new name with nothing behind it.
    new.file.sync_all()?;
    // Writing can have taken a while.
    existing(path, expected)?;
    new.replace(path)?;
    Ok(Stamp::of(&fs::metadata(path)?))
}

/// Returns what is known about the file at `path` if there is one.
fn existing(path: &Path, expected: Option<Stamp>) -> Result<Option<Metadata>, SaveError> {
    let metadata = match fs::metadata(path) {
        Ok(metadata) => metadata,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(e.into()),
    };
    match expected {
        Some(expected) if expected != Stamp::of(&metadata) => Err(SaveError::Changed),
        _ => Ok(Some(metadata)),
    }
}

/// The second file, which is removed unless it takes the place of the first one.
struct Beside {
    path: PathBuf,
    file: File,
    is_done: bool,
}

impl Beside {
    /// Creates an empty file in the folder of `path`, with the attributes of the `old` one.
    fn create(path: &Path, old: Option<&Metadata>) -> io::Result<Self> {
        static NEXT: AtomicU32 = AtomicU32::new(0);

        let process = std::process::id();
        loop {
            let number = NEXT.fetch_add(1, Ordering::Relaxed);
            // Without the name of the file, which can be as long as names can get.
            let path = path.with_file_name(format!("~blatt-{process}-{number}.tmp"));
            let mut options = OpenOptions::new();
            options.write(true).create_new(true);
            attributes::prepare(&mut options, old);
            match options.open(&path) {
                Ok(file) => {
                    return Ok(Self {
                        path,
                        file,
                        is_done: false,
                    });
                }
                // Left over from another process with the same number.
                Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {}
                Err(e) => return Err(e),
            }
        }
    }

    /// Takes the place of the file at `path`.
    fn replace(mut self, path: &Path) -> Result<(), SaveError> {
        let start = Instant::now();
        loop {
            // One step for the system, which nothing can interrupt.
            let error = match fs::rename(&self.path, path) {
                Ok(()) => {
                    self.is_done = true;
                    return Ok(());
                }
                Err(e) => SaveError::from(e),
            };
            // Both have been allowed a moment ago, so this is about somebody who has it open.
            let error = match error {
                SaveError::Protected if cfg!(windows) => SaveError::InUse,
                error => error,
            };
            if !matches!(error, SaveError::InUse) || start.elapsed() > PATIENCE.0 {
                return Err(error);
            }
            thread::sleep(PATIENCE.1);
        }
    }
}

impl Drop for Beside {
    fn drop(&mut self) {
        if !self.is_done {
            // Nothing more can be done about it.
            let _ = fs::remove_file(&self.path);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A folder of its own, which goes with everything in it.
    struct Folder(PathBuf);

    impl Folder {
        fn new(name: &str) -> Self {
            let path =
                std::env::temp_dir().join(format!("blatt-save-{name}-{}", std::process::id()));
            let _ = fs::remove_dir_all(&path);
            fs::create_dir_all(&path).unwrap();
            Self(path)
        }

        /// Writes the file `a.pdf` and returns its path.
        fn with_file(&self) -> PathBuf {
            let path = self.0.join("a.pdf");
            fs::write(&path, "old").unwrap();
            path
        }

        fn names(&self) -> Vec<String> {
            let entries = fs::read_dir(&self.0).unwrap();
            let name = |entry: io::Result<fs::DirEntry>| entry.unwrap().file_name();
            let mut names: Vec<_> = entries
                .map(|entry| name(entry).to_string_lossy().into_owned())
                .collect();
            names.sort();
            names
        }

        /// Checks that `a.pdf` is as it was, and that nothing is left beside it.
        fn assert_as_before(&self) {
            assert_eq!(fs::read(self.0.join("a.pdf")).unwrap(), b"old");
            assert_eq!(self.names(), ["a.pdf"]);
        }
    }

    impl Drop for Folder {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn a_file_is_created_and_replaced() {
        let folder = Folder::new("replace");
        let path = folder.0.join("ä b.pdf");
        let first = save(&path, b"first", None).unwrap();
        assert_eq!(read(&path).unwrap(), (b"first".to_vec(), first));
        let second = save(&path, b"second", Some(first)).unwrap();
        assert_eq!(read(&path).unwrap(), (b"second".to_vec(), second));
        assert_eq!(folder.names(), ["ä b.pdf"]);
    }

    #[test]
    fn a_save_that_ends_halfway_leaves_the_file_as_it_was() {
        let folder = Folder::new("halfway");
        let path = folder.with_file();
        let error = save_with(&path, None, |file| {
            file.write_all(&[0; 100_000])?;
            Err(io::ErrorKind::StorageFull.into())
        });
        assert!(matches!(error, Err(SaveError::Full)), "{error:?}");
        folder.assert_as_before();

        let panicked = std::panic::catch_unwind(|| {
            save_with(&path, None, |_| panic!("expected by this test"))
        });
        assert!(panicked.is_err());
        folder.assert_as_before();
    }

    #[test]
    fn a_change_by_somebody_else_is_noticed() {
        let folder = Folder::new("changed");
        let path = folder.with_file();
        let (_, stamp) = read(&path).unwrap();
        // While the second file is being written.
        let error = save_with(&path, Some(stamp), |file| {
            fs::write(&path, "theirs")?;
            file.write_all(b"mine")
        });
        assert!(matches!(error, Err(SaveError::Changed)), "{error:?}");
        assert_eq!(fs::read(&path).unwrap(), b"theirs");
        // Before that.
        let error = save(&path, b"mine", Some(stamp));
        assert!(matches!(error, Err(SaveError::Changed)), "{error:?}");
        assert_eq!(folder.names(), ["a.pdf"]);

        // The same length at another time is another file as well.
        let (_, stamp) = read(&path).unwrap();
        fs::write(&path, "again!").unwrap();
        let later = SystemTime::now() + Duration::from_secs(5);
        File::options()
            .write(true)
            .open(&path)
            .unwrap()
            .set_modified(later)
            .unwrap();
        assert!(matches!(
            save(&path, b"mine", Some(stamp)),
            Err(SaveError::Changed)
        ));
        // The user has agreed to replace it.
        save(&path, b"mine", None).unwrap();

        // If the file is gone, there is nothing to overwrite.
        let (_, stamp) = read(&path).unwrap();
        fs::remove_file(&path).unwrap();
        save(&path, b"mine", Some(stamp)).unwrap();
        assert_eq!(fs::read(&path).unwrap(), b"mine");
    }

    #[test]
    fn a_protected_file_is_left_alone() {
        let folder = Folder::new("protected");
        let path = folder.with_file();
        let set = |is_protected| {
            let mut permissions = fs::metadata(&path).unwrap().permissions();
            permissions.set_readonly(is_protected);
            fs::set_permissions(&path, permissions).unwrap();
        };
        set(true);
        // Whoever is root may write to every file.
        if File::options().write(true).open(&path).is_err() {
            let error = save(&path, b"new", None);
            assert!(matches!(error, Err(SaveError::Protected)), "{error:?}");
            folder.assert_as_before();
        }
        set(false);
    }

    #[test]
    fn a_missing_folder_is_told_from_other_errors() {
        let folder = Folder::new("missing");
        let error = save(&folder.0.join("no").join("a.pdf"), b"new", None);
        assert!(matches!(error, Err(SaveError::NoFolder)), "{error:?}");
        // A folder is no file.
        assert!(save(&folder.0, b"new", None).is_err());
        assert_eq!(folder.names(), [""; 0]);
    }

    #[cfg(unix)]
    #[test]
    fn links_and_permissions_stay() {
        use std::os::unix::fs::{PermissionsExt, symlink};

        let folder = Folder::new("unix");
        let path = folder.with_file();
        fs::set_permissions(&path, fs::Permissions::from_mode(0o640)).unwrap();
        let link = folder.0.join("link.pdf");
        symlink(&path, &link).unwrap();
        save(&link, b"new", None).unwrap();
        assert!(fs::symlink_metadata(&link).unwrap().is_symlink());
        assert_eq!(fs::read(&path).unwrap(), b"new");
        let mode = fs::metadata(&path).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o640);
    }

    #[cfg(windows)]
    mod windows {
        use std::os::windows::fs::{MetadataExt, OpenOptionsExt};
        use std::process::Command;

        use super::*;

        const SHARE_READ: u32 = 1;
        const SHARE_WRITE: u32 = 2;
        const HIDDEN: u32 = 2;

        #[test]
        fn a_file_that_somebody_has_open_is_left_alone() {
            let folder = Folder::new("open");
            let path = folder.with_file();
            // The second one lets others write to the file, but not remove it.
            for share in [SHARE_READ, SHARE_READ | SHARE_WRITE] {
                let open = File::options()
                    .read(true)
                    .share_mode(share)
                    .open(&path)
                    .unwrap();
                let error = save(&path, b"new", None);
                assert!(matches!(error, Err(SaveError::InUse)), "{error:?}");
                drop(open);
                folder.assert_as_before();
            }
        }

        #[test]
        fn a_file_that_is_open_for_a_moment_is_waited_for() {
            let folder = Folder::new("moment");
            let path = folder.with_file();
            let share = SHARE_READ | SHARE_WRITE;
            let open = File::options()
                .read(true)
                .share_mode(share)
                .open(&path)
                .unwrap();
            thread::scope(|scope| {
                scope.spawn(move || {
                    thread::sleep(Duration::from_millis(150));
                    drop(open);
                });
                save(&path, b"new", None).unwrap();
            });
            assert_eq!(fs::read(&path).unwrap(), b"new");
        }

        /// Runs `icacls`, which changes who may do what with a file or folder.
        fn icacls(path: &Path, args: &[&str]) -> String {
            let output = Command::new("icacls")
                .arg(path)
                .args(args)
                .output()
                .unwrap();
            assert!(output.status.success(), "{output:?}");
            String::from_utf8_lossy(&output.stdout).into_owned()
        }

        #[test]
        fn a_folder_without_permission_is_told_apart() {
            let folder = Folder::new("denied");
            let path = folder.with_file();
            // Nobody may create files there. `S-1-1-0` stands for everybody in every language.
            icacls(&folder.0, &["/deny", "*S-1-1-0:(WD)"]);
            let error = save(&path, b"new", None);
            icacls(&folder.0, &["/remove:d", "*S-1-1-0"]);
            assert!(matches!(error, Err(SaveError::Protected)), "{error:?}");
            folder.assert_as_before();
        }

        #[test]
        fn what_belongs_to_the_file_stays() {
            let folder = Folder::new("attributes");
            let path = folder.with_file();
            let note = "[ZoneTransfer]\r\nZoneId=3\r\n";
            let stream = folder.0.join("a.pdf:Zone.Identifier");
            fs::write(&stream, note).unwrap();
            // Only for the user from now on, whatever the folder says.
            let user = std::env::var("USERNAME").unwrap();
            icacls(&path, &["/inheritance:r", "/grant:r", &format!("{user}:F")]);
            let hidden = Command::new("attrib").arg("+h").arg(&path).status();
            assert!(hidden.unwrap().success());
            let before = fs::metadata(&path).unwrap();
            let rights = icacls(&path, &[]);
            thread::sleep(Duration::from_millis(50));

            let stamp = save(&path, b"new and longer", None).unwrap();
            let after = fs::metadata(&path).unwrap();
            assert_eq!(fs::read(&path).unwrap(), b"new and longer");
            assert_eq!(fs::read_to_string(&stream).unwrap(), note);
            assert_eq!(icacls(&path, &[]), rights);
            assert_eq!(after.creation_time(), before.creation_time());
            assert!(after.last_write_time() > before.last_write_time());
            assert_eq!(after.file_attributes() & HIDDEN, HIDDEN);
            assert_eq!(read(&path).unwrap().1, stamp);
        }
    }
}
