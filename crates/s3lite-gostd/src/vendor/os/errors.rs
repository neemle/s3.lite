use crate::prelude::*;
use crate::vendor::errors::{ErrSource, SentinelErr};

// ---------------------------------------------------------------------------------------------
// Sentinel errors
// ---------------------------------------------------------------------------------------------

pub static ErrInvalid: SentinelErr = SentinelErr::new("invalid argument");
pub static ErrPermission: SentinelErr = SentinelErr::new("permission denied");
pub static ErrNotExist: SentinelErr = SentinelErr::new("file does not exist");
pub static ErrClosed: SentinelErr = SentinelErr::new("file already closed");
pub static ErrDeadlineExceeded: SentinelErr = SentinelErr::new("i/o timeout");

/// PathError records an error and the operation and file path that caused it.
#[derive(Debug)]
pub struct PathError {
    pub Op: String,
    pub Path: String,
    pub Err: Error,
}

impl std::fmt::Display for PathError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{} {}: {}", self.Op, self.Path, errnoText(&self.Err))
    }
}

// the text of a syscall error as Go prints it ("no such file or directory"): the libc message without the
// " (os error N)" suffix Rust appends, first letter in lower case
fn errnoText(e: &Error) -> String {
    match e.downcast_ref::<std::io::Error>() {
        Some(io) if io.raw_os_error().is_some() => {
            let s = io.to_string();
            let s = s.split(" (os error").next().unwrap_or("");
            let mut c = s.chars();
            c.next().map(|f| f.to_lowercase().chain(c).collect()).unwrap_or_default()
        }
        _ => e.to_string(),
    }
}

impl std::error::Error for PathError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        let e: &(dyn std::error::Error + Send + Sync + 'static) = &*self.Err;
        Some(e)
    }
}

/// LinkError records an error during a link or symlink or rename system call and the paths that caused it.
#[derive(Debug)]
pub struct LinkError {
    pub Op: String,
    pub Old: String,
    pub New: String,
    pub Err: Error,
}

impl std::fmt::Display for LinkError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{} {} {}: {}", self.Op, self.Old, self.New, self.Err)
    }
}

impl std::error::Error for LinkError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        let e: &(dyn std::error::Error + Send + Sync + 'static) = &*self.Err;
        Some(e)
    }
}

pub(super) fn pathErr(op: &str, path: &str, e: std::io::Error) -> Error {
    PathError { Op: op.to_string(), Path: path.to_string(), Err: e.into() }.into()
}

pub(super) fn closedErr(op: &str, path: &str) -> Error {
    PathError { Op: op.to_string(), Path: path.to_string(), Err: ErrClosed.clone() }.into()
}

/// IsNotExist reports whether the error is known to report that a file or directory does not exist.
pub fn IsNotExist<E: ErrSource + ?Sized>(err: &E) -> bool {
    crate::vendor::errors::Is(err, &ErrNotExist)
}

/// IsPermission reports whether the error is known to report that permission is denied.
pub fn IsPermission<E: ErrSource + ?Sized>(err: &E) -> bool {
    crate::vendor::errors::Is(err, &ErrPermission)
}
