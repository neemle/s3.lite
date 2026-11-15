//! [`FileMode`]: a file's type and permission bits in the bit layout of Go's `os.FileMode`.
//!
//! The layout is a wire format, not a convenience: the storage REST `StatInfo.Mode` field and the FTP/SFTP listings
//! carry these values between processes, so the numbers below must never change. The type bits sit at the top of
//! the word (`DIR` is bit 31, `SYMLINK` bit 27, ...), the permission bits at the bottom (`0o777`), which is
//! *different* from the `st_mode` of POSIX (`S_IFDIR` is `0o040000`). Use [`FileMode::from_metadata`] to convert what
//! `std::fs` reports.

use serde::{Deserialize, Serialize};
use std::fmt;
use std::ops::{BitAnd, BitAndAssign, BitOr, BitOrAssign, Not};

/// Type and permission bits of a file, Go layout (see the module docs). The inner value is public: callers store it in
/// wire structs and compare raw bits.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub struct FileMode(pub u32);

impl FileMode {
    /// `d`: is a directory.
    pub const DIR: FileMode = FileMode(1 << 31);
    /// `a`: append-only.
    pub const APPEND: FileMode = FileMode(1 << 30);
    /// `l`: exclusive use.
    pub const EXCLUSIVE: FileMode = FileMode(1 << 29);
    /// `T`: temporary file (Plan 9 only).
    pub const TEMPORARY: FileMode = FileMode(1 << 28);
    /// `L`: symbolic link.
    pub const SYMLINK: FileMode = FileMode(1 << 27);
    /// `D`: device file.
    pub const DEVICE: FileMode = FileMode(1 << 26);
    /// `p`: named pipe (FIFO).
    pub const NAMED_PIPE: FileMode = FileMode(1 << 25);
    /// `S`: Unix domain socket.
    pub const SOCKET: FileMode = FileMode(1 << 24);
    /// `u`: setuid.
    pub const SETUID: FileMode = FileMode(1 << 23);
    /// `g`: setgid.
    pub const SETGID: FileMode = FileMode(1 << 22);
    /// `c`: Unix character device, when `DEVICE` is also set.
    pub const CHAR_DEVICE: FileMode = FileMode(1 << 21);
    /// `t`: sticky.
    pub const STICKY: FileMode = FileMode(1 << 20);
    /// `?`: non-regular file; nothing else is known about it.
    pub const IRREGULAR: FileMode = FileMode(1 << 19);
    /// Mask of the type bits; a regular file has none of them set.
    pub const TYPE: FileMode = FileMode(
        Self::DIR.0 | Self::SYMLINK.0 | Self::NAMED_PIPE.0 | Self::SOCKET.0 | Self::DEVICE.0 | Self::CHAR_DEVICE.0 | Self::IRREGULAR.0,
    );
    /// Mask of the Unix permission bits.
    pub const PERM: FileMode = FileMode(0o777);

    /// Whether the mode describes a directory.
    pub fn is_dir(self) -> bool {
        self.0 & Self::DIR.0 != 0
    }

    /// Whether the mode describes a regular file (no type bit is set).
    pub fn is_regular(self) -> bool {
        self.0 & Self::TYPE.0 == 0
    }

    /// The Unix permission bits (`self & PERM`).
    pub fn perm(self) -> FileMode {
        FileMode(self.0 & Self::PERM.0)
    }

    /// The type bits (`self & TYPE`).
    pub fn type_bits(self) -> FileMode {
        FileMode(self.0 & Self::TYPE.0)
    }

    /// The mode of a file as `std::fs` reports it. On Unix the permission, setuid, setgid and sticky bits and the file
    /// type are translated from `st_mode`; elsewhere only read-only vs. writable, directory and symlink are known.
    pub fn from_metadata(md: &std::fs::Metadata) -> FileMode {
        from_metadata_impl(md)
    }
}

#[cfg(unix)]
fn from_metadata_impl(md: &std::fs::Metadata) -> FileMode {
    use std::os::unix::fs::{FileTypeExt, MetadataExt};
    let ft = md.file_type();
    let raw = md.mode();
    let mut mode = FileMode(raw & 0o777);
    if ft.is_dir() {
        mode |= FileMode::DIR;
    } else if ft.is_symlink() {
        mode |= FileMode::SYMLINK;
    } else if ft.is_block_device() {
        mode |= FileMode::DEVICE;
    } else if ft.is_char_device() {
        mode |= FileMode::DEVICE | FileMode::CHAR_DEVICE;
    } else if ft.is_fifo() {
        mode |= FileMode::NAMED_PIPE;
    } else if ft.is_socket() {
        mode |= FileMode::SOCKET;
    }
    for (posix, go) in [(libc::S_ISGID, FileMode::SETGID), (libc::S_ISUID, FileMode::SETUID), (libc::S_ISVTX, FileMode::STICKY)] {
        if raw & posix as u32 != 0 {
            mode |= go;
        }
    }
    mode
}

#[cfg(not(unix))]
fn from_metadata_impl(md: &std::fs::Metadata) -> FileMode {
    let ft = md.file_type();
    let mut mode = FileMode(if md.permissions().readonly() { 0o444 } else { 0o666 });
    if ft.is_dir() {
        mode |= FileMode::DIR | FileMode(0o111);
    } else if ft.is_symlink() {
        mode |= FileMode::SYMLINK;
    }
    mode
}

/// Renders the mode like `ls -l` does and like Go's `FileMode.String`: the letters of the type bits (or `-`), then
/// `rwxrwxrwx` with `-` for each missing permission bit.
impl fmt::Display for FileMode {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        const TYPE_LETTERS: &[u8; 13] = b"dalTLDpSugct?";
        const PERM_LETTERS: &[u8; 9] = b"rwxrwxrwx";
        let mut out = String::with_capacity(13 + 9);
        for (i, letter) in TYPE_LETTERS.iter().enumerate() {
            if self.0 & (1 << (31 - i)) != 0 {
                out.push(*letter as char);
            }
        }
        if out.is_empty() {
            out.push('-');
        }
        for (i, letter) in PERM_LETTERS.iter().enumerate() {
            out.push(if self.0 & (1 << (8 - i)) != 0 { *letter as char } else { '-' });
        }
        f.write_str(&out)
    }
}

impl BitAnd for FileMode {
    type Output = FileMode;
    fn bitand(self, rhs: FileMode) -> FileMode {
        FileMode(self.0 & rhs.0)
    }
}

impl BitOr for FileMode {
    type Output = FileMode;
    fn bitor(self, rhs: FileMode) -> FileMode {
        FileMode(self.0 | rhs.0)
    }
}

impl BitAndAssign for FileMode {
    fn bitand_assign(&mut self, rhs: FileMode) {
        self.0 &= rhs.0;
    }
}

impl BitOrAssign for FileMode {
    fn bitor_assign(&mut self, rhs: FileMode) {
        self.0 |= rhs.0;
    }
}

impl Not for FileMode {
    type Output = FileMode;
    fn not(self) -> FileMode {
        FileMode(!self.0)
    }
}

impl From<u32> for FileMode {
    fn from(bits: u32) -> FileMode {
        FileMode(bits)
    }
}

impl From<FileMode> for u32 {
    fn from(mode: FileMode) -> u32 {
        mode.0
    }
}
