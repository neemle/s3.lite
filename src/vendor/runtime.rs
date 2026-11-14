//! vendor shim `runtime` (owner: G1) -- Go's `runtime` package (what s3.lite actually calls).
//!
//! `runtime.Handle` / `runtime.Builder` seen in grep are `tokio::runtime`, not this module.
//! The profiling knobs (`SetMemProfileRate`, `SetMutexProfileFraction`, `SetBlockProfileRate`) and `GC`
//! are accepted and ignored (no Go-style runtime profiler in Rust).
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use crate::prelude::*;
use std::sync::atomic::{AtomicI32, AtomicIsize, Ordering};

/// runtime.GOOS ("linux" / "windows" / "darwin" ...)
pub const GOOS: &str = if cfg!(target_os = "macos") { "darwin" } else { std::env::consts::OS };

/// runtime.GOARCH ("amd64" / "arm64" ...)
pub const GOARCH: &str = if cfg!(target_arch = "x86_64") {
    "amd64"
} else if cfg!(target_arch = "aarch64") {
    "arm64"
} else if cfg!(target_arch = "x86") {
    "386"
} else {
    std::env::consts::ARCH
};

/// runtime.Compiler
pub const Compiler: &str = "rustc";

static maxprocs: AtomicIsize = AtomicIsize::new(0);

/// runtime.NumCPU
pub fn NumCPU() -> isize {
    std::thread::available_parallelism().map(|n| n.get() as isize).unwrap_or(1)
}

/// runtime.GOMAXPROCS(n): n < 1 only queries; returns the previous setting.
pub fn GOMAXPROCS(n: isize) -> isize {
    let mut prev = maxprocs.load(Ordering::SeqCst);
    if prev <= 0 {
        prev = NumCPU();
    }
    if n >= 1 {
        maxprocs.store(n, Ordering::SeqCst);
    }
    prev
}

/// runtime.NumGoroutine (live tokio tasks of the current runtime, else 1)
pub fn NumGoroutine() -> isize {
    match tokio::runtime::Handle::try_current() {
        Ok(h) => h.metrics().num_alive_tasks() as isize + 1,
        Err(_) => 1,
    }
}

/// runtime.Version
pub fn Version() -> String {
    format!("rustc/{}", option_env!("CARGO_PKG_RUST_VERSION").unwrap_or("1.87"))
}

/// runtime.GC (no-op)
pub fn GC() {}

/// runtime.Gosched
pub fn Gosched() {
    std::thread::yield_now();
}

/// runtime.GOROOT
pub fn GOROOT() -> String {
    std::env::var("GOROOT").unwrap_or_default()
}

/// runtime.KeepAlive
pub fn KeepAlive<T>(_x: T) {}

/// runtime.LockOSThread / UnlockOSThread (no-ops)
pub fn LockOSThread() {}
pub fn UnlockOSThread() {}

static memProfileRate: AtomicI32 = AtomicI32::new(512 * 1024);
static mutexProfileFraction: AtomicI32 = AtomicI32::new(0);
static blockProfileRate: AtomicI32 = AtomicI32::new(0);

/// runtime.SetMemProfileRate
pub fn SetMemProfileRate(rate: i32) {
    memProfileRate.store(rate, Ordering::SeqCst);
}

/// runtime.SetMutexProfileFraction: returns the previous rate.
pub fn SetMutexProfileFraction(rate: i32) -> i32 {
    if rate < 0 {
        return mutexProfileFraction.load(Ordering::SeqCst);
    }
    mutexProfileFraction.swap(rate, Ordering::SeqCst)
}

/// runtime.SetBlockProfileRate
pub fn SetBlockProfileRate(rate: i32) {
    blockProfileRate.store(rate, Ordering::SeqCst);
}

/// runtime.MemStats (only the commonly consumed fields)
#[derive(Debug, Clone, Default)]
pub struct MemStats {
    pub Alloc: u64,
    pub TotalAlloc: u64,
    pub Sys: u64,
    pub Lookups: u64,
    pub Mallocs: u64,
    pub Frees: u64,
    pub HeapAlloc: u64,
    pub HeapSys: u64,
    pub HeapIdle: u64,
    pub HeapInuse: u64,
    pub HeapReleased: u64,
    pub HeapObjects: u64,
    pub StackInuse: u64,
    pub StackSys: u64,
    pub NextGC: u64,
    pub LastGC: u64,
    pub PauseTotalNs: u64,
    pub NumGC: u32,
    pub NumForcedGC: u32,
    pub GCCPUFraction: f64,
}

/// Argument accepted by `ReadMemStats` (`&mut MemStats` fills it; `&MemStats` is a no-op for call
/// sites that cannot hand out a mutable reference).
pub trait MemStatsTarget {
    fn fill(self);
}

impl MemStatsTarget for &mut MemStats {
    fn fill(self) {
        // TODO(port): no Go-style allocator statistics; use resident set size as a coarse approximation.
        if let Some(rss) = resident_bytes() {
            self.Sys = rss;
            self.HeapSys = rss;
            self.HeapInuse = rss;
            self.HeapAlloc = rss;
            self.Alloc = rss;
        }
    }
}

impl MemStatsTarget for &MemStats {
    fn fill(self) {}
}

#[cfg(target_os = "linux")]
fn resident_bytes() -> Option<u64> {
    let s = std::fs::read_to_string("/proc/self/statm").ok()?;
    let pages: u64 = s.split_whitespace().nth(1)?.parse().ok()?;
    Some(pages * 4096)
}

#[cfg(not(target_os = "linux"))]
fn resident_bytes() -> Option<u64> {
    None
}

/// runtime.ReadMemStats
pub fn ReadMemStats<T: MemStatsTarget>(m: T) {
    m.fill();
}

/// runtime.Caller: (pc, file, line, ok) -- not available.
// TODO(port): runtime.Caller/FuncForPC have no direct equivalent.
pub fn Caller(skip: isize) -> (usize, String, isize, bool) {
    (0, String::new(), 0, false)
}

/// runtime.Stack: renders the current backtrace into buf; returns bytes written.
pub fn Stack(buf: &mut [u8], all: bool) -> usize {
    let s = std::backtrace::Backtrace::force_capture().to_string();
    let n = s.len().min(buf.len());
    buf[..n].copy_from_slice(&s.as_bytes()[..n]);
    n
}
