//! PORT OF go-src/cmd/xl-storage_noatime_supported.go (34 lines)
#![warn(unused_must_use)]

// Disallow updating access times
// Add non-block to avoid syscall to attempt to set epoll on files.
pub static READ_MODE: i32 = 0 /* os.O_RDONLY */ | 0x40000 | libc::O_NONBLOCK; // O_NOATIME

// Write with data sync only used only for `xl.meta` writes
pub(crate) static WRITE_MODE: i32 = 0x1000 | libc::O_NONBLOCK; // O_DSYNC
