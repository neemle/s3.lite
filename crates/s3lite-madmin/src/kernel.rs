//! madmin-go shim: kernel.go (kernel version helpers; not referenced by ported code yet)
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use crate::prelude::*;

// VersionFromRelease converts a kernel release string like "5.15.0-91-generic"
// into a comparable uint32 (major<<16 | minor<<8 | patch). Returns 0 if it cannot be parsed.
pub fn VersionFromRelease(release: &str) -> u32 {
    let mut parts = release.split(|c: char| !c.is_ascii_digit()).filter(|s| !s.is_empty());
    let mut v: u32 = 0;
    for shift in [16u32, 8, 0] {
        let n: u32 = match parts.next() {
            Some(p) => p.parse::<u32>().unwrap_or(0).min(255),
            None => 0,
        };
        v |= n << shift;
    }
    v
}

// CurrentKernelVersion returns the running kernel version (see VersionFromRelease), 0 if unknown.
pub fn CurrentKernelVersion() -> u32 {
    kernelVersionAt("/proc/sys/kernel/osrelease")
}

// kernelVersionAt reads the kernel release from `path`; unreadable means unknown (0).
fn kernelVersionAt(path: &str) -> u32 {
    std::fs::read_to_string(path).map_or(0, |s| VersionFromRelease(s.trim()))
}

// OldKernelVersion returns true when the running kernel is older than the given version string.
pub fn OldKernelVersion(release: &str) -> bool {
    let cur = CurrentKernelVersion();
    cur != 0 && cur < VersionFromRelease(release)
}

#[cfg(test)]
#[path = "kernel_tests.rs"]
mod tests;
