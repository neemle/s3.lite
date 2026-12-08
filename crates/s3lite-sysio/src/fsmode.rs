//! [`FileMode`]: a file's type and permission bits in the bit layout of `os.FileMode`.
//!
//! The layout is a wire format, not a convenience: the storage REST `StatInfo.Mode` field carries these values between
//! processes, so the numbers below must never change. The type bits sit at the top of the word (`DIR` is bit 31,
//! `SYMLINK` bit 27, ...), the permission bits at the bottom (`0o777`), which is *different* from the `st_mode` of POSIX
//! (`S_IFDIR` is `0o040000`). Use [`FileMode::from_metadata`] to convert what `std::fs` reports.

/// Type and permission bits of a file, the reference layout (see the module docs). The inner value is public: callers
/// store it in wire structs and compare raw bits.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct FileMode(pub u32);

impl FileMode {
    /// `d`: is a directory.
    pub const DIR: FileMode = FileMode(1 << 31);
    /// `L`: symbolic link.
    pub(crate) const SYMLINK: FileMode = FileMode(1 << 27);
    /// `D`: device file.
    pub(crate) const DEVICE: FileMode = FileMode(1 << 26);
    /// `p`: named pipe (FIFO).
    pub(crate) const NAMED_PIPE: FileMode = FileMode(1 << 25);
    /// `S`: Unix domain socket.
    pub(crate) const SOCKET: FileMode = FileMode(1 << 24);
    /// `u`: setuid.
    const SETUID: FileMode = FileMode(1 << 23);
    /// `g`: setgid.
    const SETGID: FileMode = FileMode(1 << 22);
    /// `c`: Unix character device, when `DEVICE` is also set.
    const CHAR_DEVICE: FileMode = FileMode(1 << 21);
    /// `t`: sticky.
    const STICKY: FileMode = FileMode(1 << 20);
    /// Mask of the type bits; a regular file has none of them set.
    pub const TYPE: FileMode = FileMode(Self::DIR.0 | Self::SYMLINK.0 | Self::NAMED_PIPE.0 | Self::SOCKET.0 | Self::DEVICE.0 | Self::CHAR_DEVICE.0);

    /// Whether the mode describes a directory.
    pub fn is_dir(self) -> bool {
        self.0 & Self::DIR.0 != 0
    }

    /// Whether the mode describes a regular file (no type bit is set).
    pub fn is_regular(self) -> bool {
        self.0 & Self::TYPE.0 == 0
    }

    /// The mode of a file as `std::fs` reports it.
    pub fn from_metadata(metadata: &std::fs::Metadata) -> FileMode {
        use std::os::unix::fs::MetadataExt;
        FileMode::from_posix(metadata.mode())
    }

    /// The mode for the POSIX `st_mode` `raw`: the permission bits as they are, the file type and the setuid, setgid and
    /// sticky bits translated.
    fn from_posix(raw: u32) -> FileMode {
        let file_type = match raw & libc::S_IFMT {
            libc::S_IFDIR => FileMode::DIR.0,
            libc::S_IFLNK => FileMode::SYMLINK.0,
            libc::S_IFBLK => FileMode::DEVICE.0,
            libc::S_IFCHR => FileMode::DEVICE.0 | FileMode::CHAR_DEVICE.0,
            libc::S_IFIFO => FileMode::NAMED_PIPE.0,
            libc::S_IFSOCK => FileMode::SOCKET.0,
            _ => 0,
        };
        let special: u32 = [(libc::S_ISGID, FileMode::SETGID), (libc::S_ISUID, FileMode::SETUID), (libc::S_ISVTX, FileMode::STICKY)]
            .into_iter()
            .filter(|(posix, _)| raw & posix != 0)
            .fold(0, |bits, (_, mode)| bits | mode.0);
        FileMode(raw & 0o777 | file_type | special)
    }
}

#[cfg(test)]
mod tests;
