//! PORT OF go-src/internal/init/init.go (25 lines)
#![allow(unused, dead_code)] #![warn(unused_must_use)]
use super::*;
use crate::prelude::*;

// Go: func init() -- runs automatically at program start; call this from main.
pub fn init() {
    // All s3.lite operations must be under UTC.
    unsafe { std::env::set_var("TZ", "UTC") };
}
