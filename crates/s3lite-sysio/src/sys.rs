//! pkg shim `sys` -- pkg/sys (v3.16.1: rlimit-file_*.go, rlimit-memory_*.go, threads*.go)
//! (process resource limits: open files, memory, threads)
//!
//! Per platform like the Go build tags: Linux / macOS / Solaris use RLIMIT_NOFILE and RLIMIT_AS directly (macOS caps the
//! soft file limit at OPEN_MAX = 10240), FreeBSD / DragonFly set the hard limit to the soft one, Windows reports (0, 0)
//! and ignores the setters, `GetMaxThreads` reads /proc/sys/kernel/threads-max and is an error everywhere but Linux.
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

/// GetMaxOpenFileLimit - returns the maximum file descriptor number that can be opened by this process (current, max).
#[cfg(unix)]
pub fn GetMaxOpenFileLimit() -> Result<(u64, u64)> {
    getrlimit(libc::RLIMIT_NOFILE as i32)
}

/// SetMaxOpenFileLimit - sets the maximum file descriptor number that can be opened by this process.
#[cfg(unix)]
pub fn SetMaxOpenFileLimit(curLimit: u64, maxLimit: u64) -> Result<()> {
    #[allow(unused_mut)]
    let mut cur = curLimit;
    // The max file limit is 10240 on macOS, even though the max returned by Getrlimit is 1<<63-1.
    // This is OPEN_MAX in sys/syslimits.h, refer https://github.com/golang/go/issues/30401
    #[cfg(target_os = "macos")]
    {
        if cur > 10240 {
            cur = 10240;
        }
    }
    // rlimit-file_bsd.go (freebsd, dragonfly): Cur and Max are both the requested current limit
    #[cfg(any(target_os = "freebsd", target_os = "dragonfly"))]
    return setrlimit(libc::RLIMIT_NOFILE as i32, cur, cur);
    #[cfg(not(any(target_os = "freebsd", target_os = "dragonfly")))]
    setrlimit(libc::RLIMIT_NOFILE as i32, cur, maxLimit)
}

/// GetMaxMemoryLimit - returns the maximum size of the process's virtual memory (address space) in bytes.
#[cfg(unix)]
pub fn GetMaxMemoryLimit() -> Result<(u64, u64)> {
    getrlimit(libc::RLIMIT_AS as i32)
}

/// SetMaxMemoryLimit - sets the maximum size of the process's virtual memory (address space) in bytes.
#[cfg(unix)]
pub fn SetMaxMemoryLimit(curLimit: u64, maxLimit: u64) -> Result<()> {
    setrlimit(libc::RLIMIT_AS as i32, curLimit, maxLimit)
}

/// GetMaxThreads - returns the maximum number of threads that the system can create (/proc/sys/kernel/threads-max).
#[cfg(target_os = "linux")]
pub fn GetMaxThreads() -> Result<i64> {
    let b = std::fs::read_to_string("/proc/sys/kernel/threads-max")?;
    parseAtoi(&b)
}

// strconv.Atoi on the trimmed text: an optional sign and decimal digits, with Go's error texts.
#[cfg(target_os = "linux")]
fn parseAtoi(text: &str) -> Result<i64> {
    let t = text.trim();
    t.parse::<i64>().map_err(|_| {
        let digits = t.strip_prefix(['+', '-']).unwrap_or(t);
        let why = if !digits.is_empty() && digits.chars().all(|c| c.is_ascii_digit()) { "value out of range" } else { "invalid syntax" };
        anyhow!("strconv.Atoi: parsing {:?}: {}", t, why)
    })
}

/// GetMaxThreads - threads_other.go: not supported outside Linux.
#[cfg(not(target_os = "linux"))]
pub fn GetMaxThreads() -> Result<i64> {
    Err(anyhow!("getting max threads is not supported"))
}

// ---------------------------------------------------------------------------------------------
// windows
// ---------------------------------------------------------------------------------------------

/// GetMaxOpenFileLimit - nothing to do for windows: (0, 0).
#[cfg(windows)]
pub fn GetMaxOpenFileLimit() -> Result<(u64, u64)> {
    Ok((0, 0))
}

/// SetMaxOpenFileLimit - no-op on Windows.
#[cfg(windows)]
pub fn SetMaxOpenFileLimit(curLimit: u64, maxLimit: u64) -> Result<()> {
    Ok(())
}

/// GetMaxMemoryLimit - nothing to do for windows: (0, 0).
#[cfg(windows)]
pub fn GetMaxMemoryLimit() -> Result<(u64, u64)> {
    Ok((0, 0))
}

/// SetMaxMemoryLimit - no-op on Windows.
#[cfg(windows)]
pub fn SetMaxMemoryLimit(curLimit: u64, maxLimit: u64) -> Result<()> {
    Ok(())
}

#[cfg(test)]
mod tests;
