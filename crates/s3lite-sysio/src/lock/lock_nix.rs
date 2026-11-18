//! PORT OF go-src/internal/lock/lock_nix.go (102 lines)
#![warn(unused_must_use)]
use super::*;
use crate::prelude::*;
use std::os::unix::fs::OpenOptionsExt;
use std::os::unix::io::AsRawFd;

// Internal function implements support for both
// blocking and non blocking lock type.
pub(crate) fn open_locked_file_with_type(path: &str, flag: i32, perm: u32, lock_type: i32) -> Result<LockedFile> {
    let lock_type = match flock_type_for(flag) {
        Some(flags) => lock_type | flags,
        None => {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidInput,
                format!("open {}: invalid argument", path),
            )
            .into()); // &os.PathError{Op: "open", Path: path, Err: syscall.EINVAL}
        }
    };

    // os.OpenFile(path, flag|syscall.O_SYNC, perm)
    let f = open_raw(path, flag | libc::O_SYNC, perm)?;
    // f.Close() on every error path is the drop of `f`.
    flock_fd(f.as_raw_fd(), lock_type)?;

    if f.metadata()?.is_dir() {
        // &os.PathError{Op: "open", Path: path, Err: syscall.EISDIR}
        return Err(std::io::Error::other(format!("open {}: is a directory", path)).into());
    }

    Ok(LockedFile { file: OsFile(Some(f)) })
}

// flockTypeFor - the flock(2) operation a read or write open flag asks for, None for any other flag.
pub(super) fn flock_type_for(flag: i32) -> Option<i32> {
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
pub(super) fn flock_fd(fd: i32, lock_type: i32) -> Result<()> {
    let rc = unsafe { libc::flock(fd, lock_type) };
    if rc == 0 {
        return Ok(());
    }
    let error = std::io::Error::last_os_error();
    if error.raw_os_error() == Some(libc::EWOULDBLOCK) {
        return Err(ERR_ALREADY_LOCKED.into());
    }
    Err(error.into())
}

// openRaw - open with raw libc flags; the access mode comes from `flag` like os.OpenFile.
pub(super) fn open_raw(path: &str, flag: i32, perm: u32) -> std::io::Result<std::fs::File> {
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
pub fn try_locked_open_file(path: &str, flag: i32, perm: u32) -> Result<LockedFile> {
    open_locked_file_with_type(path, flag, perm, libc::LOCK_NB)
}

// LockedOpenFile - initializes a new lock and protects
// the file from concurrent access across mount points.
// This implementation doesn't support all the open
// flags and shouldn't be considered as replacement
// for os.OpenFile().
pub(crate) fn locked_open_file(path: &str, flag: i32, perm: u32) -> Result<LockedFile> {
    open_locked_file_with_type(path, flag, perm, 0)
}

// Open - Call os.OpenFile
pub fn open(path: &str, flag: i32, perm: u32) -> Result<std::fs::File> {
    Ok(open_raw(path, flag, perm)?)
}
