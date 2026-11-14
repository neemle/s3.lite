//! PORT OF go-src/internal/init/init.go (25 lines)
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use super::*;
use crate::prelude::*;

// Go: func init() -- runs automatically at program start; call this from main.
pub fn init() {
    // All s3.lite operations must be under UTC.
    unsafe { std::env::set_var("TZ", "UTC") };
}
