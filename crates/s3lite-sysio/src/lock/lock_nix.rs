//! PORT OF go-src/internal/lock/lock_nix.go (102 lines)
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use super::*;
use crate::prelude::*;
use std::os::unix::fs::OpenOptionsExt;
use std::os::unix::io::AsRawFd;

// Internal function implements support for both
// blocking and non blocking lock type.
pub fn lockedOpenFile(path: &str, flag: i32, perm: u32, lockType: i32) -> Result<LockedFile> {
    let lockType = match flockTypeFor(flag) {
        Some(t) => lockType | t,
        None => {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidInput,
                format!("open {}: invalid argument", path),
            )
            .into()); // &os.PathError{Op: "open", Path: path, Err: syscall.EINVAL}
        }
    };

    // os.OpenFile(path, flag|syscall.O_SYNC, perm)
    let f = openRaw(path, flag | libc::O_SYNC, perm)?;
    // f.Close() on every error path is the drop of `f`.
    flockFd(f.as_raw_fd(), lockType)?;

    if f.metadata()?.is_dir() {
        // &os.PathError{Op: "open", Path: path, Err: syscall.EISDIR}
        return Err(std::io::Error::other(format!("open {}: is a directory", path)).into());
    }

    Ok(LockedFile { File: OsFile(Some(f)) })
}

// flockTypeFor - the flock(2) operation a read or write open flag asks for, None for any other flag.
pub(super) fn flockTypeFor(flag: i32) -> Option<i32> {
    if flag == libc::O_RDONLY {
        Some(libc::LOCK_SH)
    } else if flag == libc::O_WRONLY
        || flag == libc::O_RDWR
        || flag == (libc::O_WRONLY | libc::O_CREAT)
        || flag == (libc::O_RDWR | libc::O_CREAT)
    {
        Some(libc::LOCK_EX)
    } else {
        None
    }
}

// flockFd - flock(2); a contended LOCK_NB request is reported as ErrAlreadyLocked.
pub(super) fn flockFd(fd: i32, lockType: i32) -> Result<()> {
    let rc = unsafe { libc::flock(fd, lockType) };
    if rc == 0 {
        return Ok(());
    }
    let e = std::io::Error::last_os_error();
    if e.raw_os_error() == Some(libc::EWOULDBLOCK) {
        return Err(ErrAlreadyLocked.into());
    }
    Err(e.into())
}

// openRaw - open with raw libc flags; the access mode comes from `flag` like os.OpenFile.
pub(super) fn openRaw(path: &str, flag: i32, perm: u32) -> std::io::Result<std::fs::File> {
    let mut oo = std::fs::OpenOptions::new();
    oo.custom_flags(flag).mode(perm);
    let acc = flag & libc::O_ACCMODE;
    oo.read(acc == libc::O_RDONLY || acc == libc::O_RDWR);
    oo.write(acc == libc::O_WRONLY || acc == libc::O_RDWR);
    if flag & libc::O_CREAT != 0 {
        oo.create(true);
    }
    oo.open(path)
}

// TryLockedOpenFile - tries a new write lock, functionality
// it is similar to LockedOpenFile with with syscall.LOCK_EX
// mode but along with syscall.LOCK_NB such that the function
// doesn't wait forever but instead returns if it cannot
// acquire a write lock.
pub fn TryLockedOpenFile(path: &str, flag: i32, perm: u32) -> Result<LockedFile> {
    lockedOpenFile(path, flag, perm, libc::LOCK_NB)
}

// LockedOpenFile - initializes a new lock and protects
// the file from concurrent access across mount points.
// This implementation doesn't support all the open
// flags and shouldn't be considered as replacement
// for os.OpenFile().
pub fn LockedOpenFile(path: &str, flag: i32, perm: u32) -> Result<LockedFile> {
    lockedOpenFile(path, flag, perm, 0)
}

// Open - Call os.OpenFile
pub fn Open(path: &str, flag: i32, perm: u32) -> Result<std::fs::File> {
    Ok(openRaw(path, flag, perm)?)
}
