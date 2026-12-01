//! The memory limit of the process (cgroup or host), moved down from api-vocabulary (services split).
use crate::cmd::host_stats;
use s3lite_types::reloc::misc::BLOCK_SIZE_V2;
use s3lite_kernel::domain::kernel::units;

pub const CGROUP_V1_MEM_LIMIT_FILE: &str = "/sys/fs/cgroup/memory/memory.limit_in_bytes";
pub const CGROUP_V2_MEM_LIMIT_FILE: &str = "/sys/fs/cgroup/memory.max";

pub fn cgroup_mem_limit() -> u64 {
    cgroup_limit_of(&[CGROUP_V2_MEM_LIMIT_FILE, CGROUP_V1_MEM_LIMIT_FILE])
}

// The memory limit the first readable of the files states, or 0 when none is readable or no limit is set.
pub fn cgroup_limit_of(files: &[&str]) -> u64 {
    let Some(buffer) = files.iter().find_map(|file| std::fs::read(file).ok()) else { return 0 };
    // The kernel can return valid but non integer values
    // but still, no need to interpret more
    let Ok(limit) = String::from_utf8_lossy(&buffer).trim().parse::<u64>() else { return 0 };
    if limit >= (100 * units::TIB) as u64 {
        // No limit set, or unreasonably high. Ignore
        return 0;
    }
    limit
}

pub fn available_memory() -> u64 {
    available_memory_of(cgroup_mem_limit(), host_stats::available_memory())
}

// 90% of the cgroup limit when one is set, else 90% of the memory of the host, else 4 GiB when neither is known.
pub fn available_memory_of(cgroup_limit: u64, host_memory: Option<u64>) -> u64 {
    if cgroup_limit > 0 {
        return (cgroup_limit * 9) / 10;
    }
    host_memory.map_or(2048 * (BLOCK_SIZE_V2 as u64) * 2, |memory| (memory * 9) / 10)
}

#[cfg(test)]
#[path = "moved_memory_limit_tests.rs"]
mod moved_memory_limit_tests;
