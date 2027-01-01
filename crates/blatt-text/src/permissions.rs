//! What a document lets its readers do.

use blatt_crypt::Encryption;

/// What the author of a document lets its readers do.
///
/// Only an encrypted file can forbid anything, and whoever opens it with the password of its owner
/// may do everything all the same.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Permissions {
    pub print: bool,
    /// Whether text may leave the document. Searching and selecting it is not meant.
    pub copy: bool,
    /// Whether pages may be rotated, moved, inserted and deleted.
    pub arrange: bool,
    /// Whether annotations may be added, changed and deleted.
    pub annotate: bool,
}

impl Permissions {
    /// The permissions of a file that forbids nothing.
    pub const ALL: Self = Self {
        print: true,
        copy: true,
        arrange: true,
        annotate: true,
    };

    /// Reads what a file allows to those who have opened it with the password for users.
    pub(crate) fn of(encryption: &Encryption<'_>) -> Self {
        Self::from_flags(encryption.flags(), encryption.revision())
    }

    /// Reads the flags of `/P`, of which the PDF standard counts the lowest as bit 1.
    ///
    /// Two more bits change nothing here. Without bit 12 a document may still be printed as a
    /// picture, which is all that Blatt does, and bit 10 is about programs that read it aloud.
    ///
    /// `revision` is the one of the encryption. Before the third one, bit 11 had no meaning.
    fn from_flags(flags: u32, revision: u8) -> Self {
        let is_set = |bit: u32| flags & 1 << (bit - 1) != 0;
        Self {
            print: is_set(3),
            copy: is_set(5),
            arrange: is_set(4) || revision >= 3 && is_set(11),
            // The one for changes of any kind does not include this one.
            annotate: is_set(6),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_oldest_encryption_has_no_permission_of_its_own_for_pages() {
        // Everything but bit 4 for changes; bit 11 is set because the standard reserves it.
        let flags = !8;
        assert!(!Permissions::from_flags(flags, 2).arrange);
        assert!(Permissions::from_flags(flags, 3).arrange);
        assert!(Permissions::from_flags(8, 2).arrange);
    }
}
