//! Process resource limits: open files, address space and the thread limit of the kernel.
use anyhow::Result;

fn getrlimit(resource: i32) -> Result<(u64, u64)> {
    let mut rl = libc::rlimit { rlim_cur: 0, rlim_max: 0 };
    // SAFETY: rl is a valid out pointer.
    let rc = unsafe { libc::getrlimit(resource as _, &mut rl) };
    if rc != 0 {
        return Err(std::io::Error::last_os_error().into());
    }
    Ok((rl.rlim_cur, rl.rlim_max))
}

fn setrlimit(resource: i32, current: u64, max: u64) -> Result<()> {
    let rl = libc::rlimit { rlim_cur: current, rlim_max: max };
    // SAFETY: rl is a valid pointer.
    let rc = unsafe { libc::setrlimit(resource as _, &rl) };
    if rc != 0 {
        return Err(std::io::Error::last_os_error().into());
    }
    Ok(())
}

/// The limit of open file descriptors of the process (soft, hard).
pub fn get_max_open_file_limit() -> Result<(u64, u64)> {
    getrlimit(libc::RLIMIT_NOFILE as i32)
}

/// Sets the soft and the hard limit of open file descriptors.
pub fn set_max_open_file_limit(cur_limit: u64, max_limit: u64) -> Result<()> {
    setrlimit(libc::RLIMIT_NOFILE as i32, cur_limit, max_limit)
}

/// The process limit of the address space (soft, hard) in bytes.
pub(crate) fn get_max_memory_limit() -> Result<(u64, u64)> {
    getrlimit(libc::RLIMIT_AS as i32)
}

/// The maximum number of threads the system can create (`/proc/sys/kernel/threads-max`).
pub(crate) fn get_max_threads() -> Result<i64> {
    read_number("/proc/sys/kernel/threads-max")
}

fn read_number(file: &str) -> Result<i64> {
    Ok(std::fs::read_to_string(file)?.trim().parse()?)
}

#[cfg(test)]
mod tests;
