//! PORT OF go-src/internal/disk/fdatasync_unsupported.go (35 lines)
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use super::*;
use crate::prelude::*;

// Fdatasync is a no-op
// TODO(port): Go build tag is !linux && !netbsd && !freebsd && !darwin && !openbsd; mod.rs does not gate this file.
pub fn Fdatasync(f: &std::fs::File) -> Result<()> {
    Ok(())
}

// FadviseDontNeed is a no-op
pub fn FadviseDontNeed(f: &std::fs::File) -> Result<()> {
    Ok(())
}
