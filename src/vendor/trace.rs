//! vendor shim `trace` (owner: G4) -- stand-in for Go runtime/trace.
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use crate::prelude::*;
use std::sync::atomic::{AtomicBool, Ordering};

static enabled: AtomicBool = AtomicBool::new(false);

/// Start enables tracing for the current program, writing to w.
/// While tracing, the trace will be buffered and written to w.
/// Start returns an error if tracing is already enabled.
pub fn Start<W>(w: &W) -> Result<()> {
    // TODO(port): Go execution tracer has no Rust equivalent; this only tracks the enabled flag
    if enabled.swap(true, Ordering::SeqCst) {
        return Err(anyhow!("tracing is already enabled"));
    }
    Ok(())
}

/// Stop stops the current tracing, if any.
pub fn Stop() {
    enabled.store(false, Ordering::SeqCst);
}

/// IsEnabled reports whether tracing is enabled.
pub fn IsEnabled() -> bool {
    enabled.load(Ordering::SeqCst)
}
