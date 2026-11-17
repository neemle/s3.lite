//! pkg shim `sys` -- pkg/sys (v3.16.1: rlimit-file_*.go, rlimit-memory_*.go, threads*.go)
//! (process resource limits: open files, memory, threads)
//!
//! Linux only: RLIMIT_NOFILE and RLIMIT_AS are used directly and `GetMaxThreads` reads /proc/sys/kernel/threads-max.
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use crate::prelude::*;

// extra crates: libc (already in Cargo.toml)

fn getrlimit(resource: i32) -> Result<(u64, u64)> {
    let mut rl = libc::rlimit { rlim_cur: 0, rlim_max: 0 };
    // SAFETY: rl is a valid out pointer.
    let rc = unsafe { libc::getrlimit(resource as _, &mut rl) };
    if rc != 0 {
        return Err(anyhow::Error::new(std::io::Error::last_os_error()));
    }
    Ok((rl.rlim_cur as u64, rl.rlim_max as u64))
}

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
pub fn GetMaxOpenFileLimit() -> Result<(u64, u64)> {
    getrlimit(libc::RLIMIT_NOFILE as i32)
}

/// SetMaxOpenFileLimit - sets the maximum file descriptor number that can be opened by this process.
pub fn SetMaxOpenFileLimit(curLimit: u64, maxLimit: u64) -> Result<()> {
    setrlimit(libc::RLIMIT_NOFILE as i32, curLimit, maxLimit)
}

/// GetMaxMemoryLimit - returns the maximum size of the process's virtual memory (address space) in bytes.
pub fn GetMaxMemoryLimit() -> Result<(u64, u64)> {
    getrlimit(libc::RLIMIT_AS as i32)
}

/// SetMaxMemoryLimit - sets the maximum size of the process's virtual memory (address space) in bytes.
pub fn SetMaxMemoryLimit(curLimit: u64, maxLimit: u64) -> Result<()> {
    setrlimit(libc::RLIMIT_AS as i32, curLimit, maxLimit)
}

/// GetMaxThreads - returns the maximum number of threads that the system can create (/proc/sys/kernel/threads-max).
pub fn GetMaxThreads() -> Result<i64> {
    let b = std::fs::read_to_string("/proc/sys/kernel/threads-max")?;
    parseAtoi(&b)
}

// strconv.Atoi on the trimmed text: an optional sign and decimal digits, with Go's error texts.
fn parseAtoi(text: &str) -> Result<i64> {
    let t = text.trim();
    t.parse::<i64>().map_err(|_| {
        let digits = t.strip_prefix(['+', '-']).unwrap_or(t);
        let why = if !digits.is_empty() && digits.chars().all(|c| c.is_ascii_digit()) { "value out of range" } else { "invalid syntax" };
        anyhow!("strconv.Atoi: parsing {:?}: {}", t, why)
    })
}

#[cfg(test)]
mod tests;
