//! silo-pkg shim `sys` (owner: G5) -- github.com/pgsty/silo-pkg/v3/sys
//! (process resource limits: open files, memory, threads)
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use crate::prelude::*;

// extra crates: libc (already in Cargo.toml)

// ---------------------------------------------------------------------------------------------
// unix
// ---------------------------------------------------------------------------------------------

#[cfg(unix)]
fn getrlimit(resource: i32) -> Result<(u64, u64)> {
    let mut rl = libc::rlimit { rlim_cur: 0, rlim_max: 0 };
    // SAFETY: rl is a valid out pointer.
    let rc = unsafe { libc::getrlimit(resource as _, &mut rl) };
    if rc != 0 {
        return Err(anyhow::Error::new(std::io::Error::last_os_error()));
    }
    Ok((rl.rlim_cur as u64, rl.rlim_max as u64))
}

#[cfg(unix)]
fn setrlimit(resource: i32, cur: u64, max: u64) -> Result<()> {
    let rl = libc::rlimit { rlim_cur: cur as libc::rlim_t, rlim_max: max as libc::rlim_t };
    // SAFETY: rl is a valid pointer.
    let rc = unsafe { libc::setrlimit(resource as _, &rl) };
    if rc != 0 {
        return Err(anyhow::Error::new(std::io::Error::last_os_error()));
    }
    Ok(())
}

/// GetMaxOpenFileLimit - returns the maximum number of open file descriptors (current, max).
#[cfg(unix)]
pub fn GetMaxOpenFileLimit() -> Result<(u64, u64)> {
    getrlimit(libc::RLIMIT_NOFILE as i32)
}

/// SetMaxOpenFileLimit - sets the open file descriptors limit.
#[cfg(unix)]
pub fn SetMaxOpenFileLimit(curLimit: u64, maxLimit: u64) -> Result<()> {
    #[allow(unused_mut)]
    let mut cur = curLimit;
    // macOS refuses limits above OPEN_MAX (10240) for the soft limit.
    #[cfg(target_os = "macos")]
    {
        if cur > 10240 {
            cur = 10240;
        }
    }
    setrlimit(libc::RLIMIT_NOFILE as i32, cur, maxLimit)
}

/// GetMaxMemoryLimit - returns the maximum address space (virtual memory) limit (current, max).
#[cfg(unix)]
pub fn GetMaxMemoryLimit() -> Result<(u64, u64)> {
    getrlimit(libc::RLIMIT_AS as i32)
}

/// SetMaxMemoryLimit - sets the address space limit.
#[cfg(unix)]
pub fn SetMaxMemoryLimit(curLimit: u64, maxLimit: u64) -> Result<()> {
    setrlimit(libc::RLIMIT_AS as i32, curLimit, maxLimit)
}

/// GetMaxThreads - returns the maximum number of threads the kernel allows.
#[cfg(target_os = "linux")]
pub fn GetMaxThreads() -> Result<u64> {
    let b = std::fs::read_to_string("/proc/sys/kernel/threads-max")?;
    Ok(b.trim().parse::<u64>()?)
}

/// GetMaxThreads - not supported on this platform.
#[cfg(all(unix, not(target_os = "linux")))]
pub fn GetMaxThreads() -> Result<u64> {
    // Nothing to do on non-linux unix platforms.
    Ok(0)
}

// ---------------------------------------------------------------------------------------------
// windows
// ---------------------------------------------------------------------------------------------

/// GetMaxOpenFileLimit - Windows has no such limit, report a fixed value like the Go package.
#[cfg(windows)]
pub fn GetMaxOpenFileLimit() -> Result<(u64, u64)> {
    // Nothing to do for windows.
    Ok((8192, 8192))
}

/// SetMaxOpenFileLimit - no-op on Windows.
#[cfg(windows)]
pub fn SetMaxOpenFileLimit(curLimit: u64, maxLimit: u64) -> Result<()> {
    Ok(())
}

/// GetMaxMemoryLimit - no limit reported on Windows.
#[cfg(windows)]
pub fn GetMaxMemoryLimit() -> Result<(u64, u64)> {
    Ok((0, 0))
}

/// SetMaxMemoryLimit - no-op on Windows.
#[cfg(windows)]
pub fn SetMaxMemoryLimit(curLimit: u64, maxLimit: u64) -> Result<()> {
    Ok(())
}

/// GetMaxThreads - nothing to do on Windows.
#[cfg(windows)]
pub fn GetMaxThreads() -> Result<u64> {
    Ok(0)
}
