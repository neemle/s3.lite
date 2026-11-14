//! vendor shim `debug` (owner: G1) -- stand-in for Go runtime/debug.
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use crate::prelude::*;
use std::sync::atomic::{AtomicI64, Ordering};

/// Stack returns a formatted stack trace of the goroutine that calls it.
pub fn Stack() -> String {
    std::backtrace::Backtrace::force_capture().to_string()
}

/// PrintStack prints to standard error the stack trace returned by Stack.
pub fn PrintStack() {
    eprint!("{}", Stack());
}

static gcPercent: AtomicI64 = AtomicI64::new(100);
static memoryLimit: AtomicI64 = AtomicI64::new(i64::MAX);
static maxThreads: AtomicI64 = AtomicI64::new(10000);

/// SetGCPercent sets the garbage collection target percentage and returns the previous setting (no-op in Rust).
pub fn SetGCPercent(percent: i64) -> i64 {
    gcPercent.swap(percent, Ordering::SeqCst)
}

/// SetMemoryLimit provides the runtime with a soft memory limit and returns the previous setting (no-op in Rust).
pub fn SetMemoryLimit(limit: i64) -> i64 {
    if limit < 0 {
        return memoryLimit.load(Ordering::SeqCst);
    }
    memoryLimit.swap(limit, Ordering::SeqCst)
}

/// SetMaxThreads sets the maximum number of operating system threads (no-op in Rust).
pub fn SetMaxThreads(threads: i64) -> i64 {
    maxThreads.swap(threads, Ordering::SeqCst)
}

/// SetMaxStack sets the maximum amount of memory that can be used by a single goroutine stack (no-op in Rust).
pub fn SetMaxStack(bytes: i64) -> i64 {
    0
}

/// SetPanicOnFault controls the runtime's behavior when a program faults at an unexpected address (no-op).
pub fn SetPanicOnFault(enabled: bool) -> bool {
    false
}

/// FreeOSMemory forces a garbage collection followed by an attempt to return as much memory to the OS as possible (no-op).
pub fn FreeOSMemory() {}

/// GCStats collect information about recent garbage collections.
#[derive(Clone, Debug)]
pub struct GCStats {
    /// time of last collection
    pub LastGC: crate::domain::kernel::gotime::Time,
    /// number of garbage collections
    pub NumGC: i64,
    /// total pause for all collections
    pub PauseTotal: Duration,
    /// pause history, most recent first
    pub Pause: Vec<Duration>,
    /// pause end times history, most recent first
    pub PauseEnd: Vec<crate::domain::kernel::gotime::Time>,
    /// pause duration quantiles
    pub PauseQuantiles: Vec<Duration>,
}

impl Default for GCStats {
    fn default() -> Self {
        GCStats {
            LastGC: crate::domain::kernel::gotime::Time(chrono::DateTime::<chrono::Utc>::UNIX_EPOCH),
            NumGC: 0,
            PauseTotal: Duration::default(),
            Pause: Vec::new(),
            PauseEnd: Vec::new(),
            PauseQuantiles: Vec::new(),
        }
    }
}

/// ReadGCStats reads statistics about garbage collection into stats.
/// TODO(port): Rust has no GC; leaves the history empty and zeroes the quantiles (no real data).
pub fn ReadGCStats(stats: &mut GCStats) {
    stats.LastGC = crate::domain::kernel::gotime::Time(chrono::DateTime::<chrono::Utc>::UNIX_EPOCH);
    stats.NumGC = 0;
    stats.PauseTotal = Duration::default();
    stats.Pause.clear();
    stats.PauseEnd.clear();
    for q in stats.PauseQuantiles.iter_mut() {
        *q = Duration::default();
    }
}

/// BuildInfo represents the build information read from a Go binary (minimal).
#[derive(Clone, Debug, Default)]
pub struct BuildInfo {
    pub GoVersion: String,
    pub Path: String,
}

/// ReadBuildInfo returns the build information embedded in the running binary.
pub fn ReadBuildInfo() -> Option<BuildInfo> {
    Some(BuildInfo { GoVersion: String::new(), Path: env!("CARGO_PKG_NAME").to_string() })
}
