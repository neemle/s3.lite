//! vendor shim `fgprof` (owner: G4) -- stand-in for github.com/felixge/fgprof (wall-clock "full goroutine" profiler).
//! There is no Rust equivalent; Start returns a stop function that finishes without writing a profile.
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use crate::prelude::*;
use std::sync::Arc;

/// Format decides how the ProfileData is serialized.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Format {
    /// FormatFolded is used by Brendan Gregg's FlameGraph utility.
    Folded,
    /// FormatPprof is used by Google's pprof utility.
    Pprof,
}

pub const FormatFolded: Format = Format::Folded;
pub const FormatPprof: Format = Format::Pprof;

/// Start begins profiling the goroutines of the program and returns a function that needs to be invoked
/// by the caller to stop the profiling and write the results to w using the given format.
pub fn Start<W: ?Sized>(w: &W, format: Format) -> Arc<dyn Fn() -> Result<()> + Send + Sync> {
    // TODO(port): no goroutine/wall-clock sampler available in Rust; the stop function is a no-op.
    Arc::new(|| Ok(()))
}
