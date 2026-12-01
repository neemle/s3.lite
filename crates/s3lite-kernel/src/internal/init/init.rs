//! PORT OF go-src/internal/init/init.go (25 lines)
#![warn(unused_must_use)]

use crate::pkg::envname::WRITE_PROCESS_VALUE;
use std::ffi::OsStr;

// Go: func init() -- runs automatically at program start; call this from main.
pub fn init() {
    init_with(WRITE_PROCESS_VALUE);
}

fn init_with(set: impl FnOnce(&str, &OsStr)) {
    // All s3.lite operations must be under UTC.
    set("TZ", OsStr::new("UTC"));
}

#[cfg(test)]
#[path = "init_tests.rs"]
mod tests;
