//! PORT OF go-src/internal/lock/lock_nix.go (102 lines)
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use super::*;
use crate::prelude::*;
use std::os::unix::fs::OpenOptionsExt;
use std::os::unix::io::AsRawFd;

// Internal function implements support for both
// blocking and non blocking lock type.
pub fn lockedOpenFile(path: &str, flag: i32, perm: u32, lockType: i32) -> Result<LockedFile> {
    let mut lockType = lockType;
    // switch flag
    if flag == libc::O_RDONLY {
        lockType |= libc::LOCK_SH;
    } else if flag == libc::O_WRONLY
        || flag == libc::O_RDWR
        || flag == (libc::O_WRONLY | libc::O_CREAT)
        || flag == (libc::O_RDWR | libc::O_CREAT)
    {
        lockType |= libc::LOCK_EX;
    } else {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            format!("open {}: invalid argument", path),
        )
        .into()); // &os.PathError{Op: "open", Path: path, Err: syscall.EINVAL}
    }

    let mut oo = std::fs::OpenOptions::new();
    oo.custom_flags(flag | libc::O_SYNC).mode(perm);
    // os.OpenFile(path, flag|syscall.O_SYNC, perm)
    let acc = flag & libc::O_ACCMODE;
    oo.read(acc == libc::O_RDONLY || acc == libc::O_RDWR);
    oo.write(acc == libc::O_WRONLY || acc == libc::O_RDWR);
    if flag & libc::O_CREAT != 0 {
        oo.create(true);
    }
    let f = oo.open(path)?;

    let rc = unsafe { libc::flock(f.as_raw_fd(), lockType) };
    if rc != 0 {
        let e = std::io::Error::last_os_error();
        drop(f); // f.Close()
        if e.raw_os_error() == Some(libc::EWOULDBLOCK) {
            return Err(ErrAlreadyLocked.into());
        }
        return Err(e.into());
    }

    let st = match std::fs::metadata(path) {
        Ok(st) => st,
        Err(e) => {
            drop(f); // f.Close()
            return Err(e.into());
        }
    };

    if st.is_dir() {
        drop(f); // f.Close()
        return Err(std::io::Error::new(
            std::io::ErrorKind::Other,
            format!("open {}: is a directory", path),
        )
        .into()); // &os.PathError{Op: "open", Path: path, Err: syscall.EISDIR}
    }

    Ok(LockedFile { File: OsFile(Some(f)) })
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
    let mut oo = std::fs::OpenOptions::new();
    oo.custom_flags(flag).mode(perm);
    let acc = flag & libc::O_ACCMODE;
    oo.read(acc == libc::O_RDONLY || acc == libc::O_RDWR);
    oo.write(acc == libc::O_WRONLY || acc == libc::O_RDWR);
    if flag & libc::O_CREAT != 0 {
        oo.create(true);
    }
    Ok(oo.open(path)?)
}
