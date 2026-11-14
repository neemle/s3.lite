//! PORT OF go-src/internal/lock/lock.go (99 lines)
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use super::*;
use crate::prelude::*;
use parking_lot::Mutex as PMutex;

// Package lock - implements filesystem locking wrappers around an
// open file descriptor.

// ErrAlreadyLocked is returned if the underlying fd is already locked.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[error("file already locked")]
pub struct ErrAlreadyLockedError;
pub const ErrAlreadyLocked: ErrAlreadyLockedError = ErrAlreadyLockedError;

// RLockedFile represents a read locked file, implements a special
// closer which only closes the associated *os.File when the ref count.
// has reached zero, i.e when all the readers have given up their locks.
#[derive(Debug)]
pub struct RLockedFile {
    pub LockedFile: LockedFile,
    pub mutex: PMutex<()>,
    pub refs: std::sync::atomic::AtomicIsize, // Holds read lock refs.
}

impl std::ops::Deref for RLockedFile {
    type Target = LockedFile;
    fn deref(&self) -> &LockedFile {
        &self.LockedFile
    }
}

impl RLockedFile {
    // IsClosed - Check if the rlocked file is already closed.
    pub fn IsClosed(&self) -> bool {
        let _g = self.mutex.lock();
        self.refs.load(std::sync::atomic::Ordering::SeqCst) == 0
    }

    // IncLockRef - is used by called to indicate lock refs.
    pub fn IncLockRef(&self) {
        let _g = self.mutex.lock();
        self.refs.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
    }

    // Close - this closer implements a special closer
    // closes the underlying fd only when the refs
    // reach zero.
    pub fn Close(&mut self) -> Result<()> {
        let _g = self.mutex.lock();

        if self.refs.load(std::sync::atomic::Ordering::SeqCst) == 0 {
            return Err(std::io::Error::from(std::io::ErrorKind::InvalidInput).into()); // os.ErrInvalid
        }

        let n = self.refs.fetch_sub(1, std::sync::atomic::Ordering::SeqCst) - 1;
        let mut err: Result<()> = Ok(());
        if n == 0 {
            err = self.LockedFile.File.Close();
        }

        err
    }
}

// Provides a new initialized read locked struct from *os.File
pub fn newRLockedFile(lkFile: Option<LockedFile>) -> Result<RLockedFile> {
    let lkFile = match lkFile {
        None => return Err(std::io::Error::from(std::io::ErrorKind::InvalidInput).into()), // os.ErrInvalid
        Some(f) => f,
    };

    Ok(RLockedFile {
        LockedFile: lkFile,
        mutex: PMutex::new(()),
        refs: std::sync::atomic::AtomicIsize::new(1),
    })
}

// RLockedOpenFile - returns a wrapped read locked file, if the file
// doesn't exist at path returns an error.
pub fn RLockedOpenFile(path: &str) -> Result<RLockedFile> {
    let lkFile = LockedOpenFile(path, libc::O_RDONLY, 0o666)?;

    newRLockedFile(Some(lkFile))
}

// LockedFile represents a locked file
#[derive(Debug)]
pub struct LockedFile {
    pub File: OsFile,
}

// OsFile mimics *os.File: holds the file, `Close` drops it.
#[derive(Debug)]
pub struct OsFile(pub Option<std::fs::File>);

impl OsFile {
    pub fn Close(&mut self) -> Result<()> {
        match self.0.take() {
            Some(_f) => Ok(()),
            None => Err(std::io::Error::from(std::io::ErrorKind::InvalidInput).into()), // os.ErrClosed
        }
    }
}

impl std::ops::Deref for LockedFile {
    type Target = OsFile;
    fn deref(&self) -> &OsFile {
        &self.File
    }
}
