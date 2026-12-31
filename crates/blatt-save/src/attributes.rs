//! What belongs to a file besides its contents, and has to be carried over to a new one.

pub use system::{copy, prepare};

#[cfg(unix)]
mod system {
    use std::fs::{File, Metadata, OpenOptions};
    use std::os::unix::fs::OpenOptionsExt;
    use std::path::Path;

    /// Prepares creating a file in the place of the `old` one.
    pub fn prepare(options: &mut OpenOptions, old: Option<&Metadata>) {
        if old.is_some() {
            // Nobody else gets to see it before it has the right permissions.
            options.mode(0o600);
        }
    }

    /// Copies as much as possible to the `new` file. It is better to lose some of it than what
    /// the user has done.
    pub fn copy(_: &Path, old: &Metadata, _: &Path, new: &File) {
        let _ = new.set_permissions(old.permissions());
    }
}

#[cfg(windows)]
mod system {
    #![expect(
        unsafe_code,
        reason = "the standard library cannot copy the permissions of Windows"
    )]
    #![warn(clippy::undocumented_unsafe_blocks)]

    use std::ffi::OsString;
    use std::fs::{self, File, FileTimes, Metadata, OpenOptions};
    use std::os::windows::fs::{FileTimesExt, MetadataExt, OpenOptionsExt};
    use std::path::Path;

    use windows::Win32::Security::{
        DACL_SECURITY_INFORMATION, GetFileSecurityW, PSECURITY_DESCRIPTOR, SetFileSecurityW,
    };
    use windows::core::HSTRING;

    /// Attributes that the user can set: hidden, system, archive, not indexed, and encrypted by
    /// the file system. A file with the last one must not get onto the disk without it.
    const KEPT: u32 = 0x2 | 0x4 | 0x20 | 0x2000 | 0x4000;
    /// Part of a file with the note that it is from the internet.
    const ORIGIN: &str = ":Zone.Identifier";

    /// Prepares creating a file in the place of the `old` one.
    pub fn prepare(options: &mut OpenOptions, old: Option<&Metadata>) {
        if let Some(old) = old {
            options.attributes(old.file_attributes() & KEPT);
        }
    }

    /// Copies as much as possible from the file at `from` to the one at `to`, which is open as
    /// `new`. It is better to lose some of it than what the user has done.
    pub fn copy(from: &Path, old: &Metadata, to: &Path, new: &File) {
        if let Ok(created) = old.created() {
            let _ = new.set_times(FileTimes::new().set_created(created));
        }
        let origin = |path: &Path| {
            let mut name = OsString::from(path);
            name.push(ORIGIN);
            name
        };
        if let Ok(note) = fs::read(origin(from)) {
            let _ = fs::write(origin(to), note);
        }
        copy_permissions(from, to);
    }

    /// Copies who may do what with a file. Otherwise the new one would be for everybody whom its
    /// folder is for.
    fn copy_permissions(from: &Path, to: &Path) {
        let (from, to) = (HSTRING::from(from), HSTRING::from(to));
        let mut needed = 0;
        // SAFETY: Without a buffer, this only tells the length that it would need.
        let _ =
            unsafe { GetFileSecurityW(&from, DACL_SECURITY_INFORMATION.0, None, 0, &mut needed) };
        // The description has to begin at a multiple of its largest numbers.
        let mut buffer = vec![0u64; (needed as usize).div_ceil(size_of::<u64>())];
        let length = (buffer.len() * size_of::<u64>()) as u32;
        let description = PSECURITY_DESCRIPTOR(buffer.as_mut_ptr().cast());
        // SAFETY: The buffer has `length` bytes and lives until the end of this function. The
        // second call reads what the first one has written there, and only if that has worked.
        unsafe {
            let information = DACL_SECURITY_INFORMATION;
            let read =
                GetFileSecurityW(&from, information.0, Some(description), length, &mut needed);
            if read.as_bool() {
                let _ = SetFileSecurityW(&to, information, description);
            }
        }
    }
}
