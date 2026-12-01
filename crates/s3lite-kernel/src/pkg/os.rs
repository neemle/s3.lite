//! pkg shim `os` (owner: G5) -- pkg/os
#![warn(unused_must_use)]
use crate::prelude::Error;

fn io_kind(err: &Error) -> Option<std::io::ErrorKind> {
    for cause in err.chain() {
        if let Some(error) = s3lite_errkit::find::<_, std::io::Error>(&cause) {
            return Some(error.kind());
        }
    }
    None
}

/// IsNotExist reports whether the error is known to report that a file or directory does not exist.
pub fn is_not_exist(err: &Error) -> bool {
    if io_kind(err) == Some(std::io::ErrorKind::NotFound) {
        return true;
    }
    let text = err.to_string();
    text.contains("no such file or directory") || text.contains("file does not exist") || text.contains("The system cannot find the")
}

/// IsTimeout reports whether the error is a timeout.
pub fn is_timeout(err: &Error) -> bool {
    io_kind(err) == Some(std::io::ErrorKind::TimedOut)
}

#[cfg(test)]
#[path = "os_tests.rs"]
mod tests;

