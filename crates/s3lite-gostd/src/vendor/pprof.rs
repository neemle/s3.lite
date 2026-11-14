//! vendor shim `pprof` (owner: G4) -- stand-in for Go's runtime/pprof.
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use crate::prelude::*;
use std::io::Write;

/// A Profile is a collection of stack traces (named profile: heap, block, mutex, goroutine, threadcreate, ...).
#[derive(Clone, Debug)]
pub struct Profile {
    name: String,
}

/// Lookup returns the profile with the given name. Go returns nil for unknown names;
/// here a Profile is always returned and unknown names are written as empty.
pub fn Lookup(name: &str) -> Profile {
    Profile { name: name.to_string() }
}

/// Profiles returns a slice of all the known profiles.
pub fn Profiles() -> Vec<Profile> {
    ["goroutine", "threadcreate", "heap", "allocs", "block", "mutex"]
        .iter()
        .map(|n| Profile { name: n.to_string() })
        .collect()
}

impl Profile {
    /// Name returns this profile's name.
    pub fn Name(&self) -> String {
        self.name.clone()
    }

    /// Count returns the number of execution stacks currently in the profile.
    pub fn Count(&self) -> i32 {
        0
    }

    /// WriteTo writes a pprof-formatted snapshot of the profile to w.
    /// TODO(port): Rust has no runtime profiler; this writes a textual placeholder
    /// (a real implementation would encode a gzipped profile.proto, e.g. via the `pprof` crate).
    pub fn WriteTo(&self, w: &mut dyn Write, debug: i32) -> Result<()> {
        if debug > 0 {
            writeln!(w, "{} profile: total 0", self.name)?;
        }
        Ok(())
    }
}

/// StartCPUProfile enables CPU profiling for the current process.
/// TODO(port): no CPU profiler available; no-op (output file is left empty).
pub fn StartCPUProfile<W: ?Sized>(w: &W) -> Result<()> {
    Ok(())
}

/// StopCPUProfile stops the current CPU profile, if any.
pub fn StopCPUProfile() {}
