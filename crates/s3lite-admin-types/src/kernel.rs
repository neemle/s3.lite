//! madmin-go shim: kernel.go (kernel version helpers; not referenced by ported code yet)
#![warn(unused_must_use)]

// VersionFromRelease converts a kernel release string like "5.15.0-91-generic"
// into a comparable uint32 (major<<16 | minor<<8 | patch). Returns 0 if it cannot be parsed.
pub fn version_from_release(release: &str) -> u32 {
    let mut parts = release.split(|character: char| !character.is_ascii_digit()).filter(|part| !part.is_empty());
    let mut version: u32 = 0;
    for shift in [16u32, 8, 0] {
        let n: u32 = match parts.next() {
            Some(part) => part.parse::<u32>().unwrap_or(0).min(255),
            None => 0,
        };
        version |= n << shift;
    }
    version
}

// CurrentKernelVersion returns the running kernel version (see VersionFromRelease), 0 if unknown.
pub fn current_kernel_version() -> u32 {
    kernel_version_at("/proc/sys/kernel/osrelease")
}

// kernelVersionAt reads the kernel release from `path`; unreadable means unknown (0).
fn kernel_version_at(path: &str) -> u32 {
    std::fs::read_to_string(path).map_or(0, |text| version_from_release(text.trim()))
}

// OldKernelVersion returns true when the running kernel is older than the given version string.
pub fn old_kernel_version(release: &str) -> bool {
    let current = current_kernel_version();
    current != 0 && current < version_from_release(release)
}

#[cfg(test)]
#[path = "kernel_tests.rs"]
mod tests;
