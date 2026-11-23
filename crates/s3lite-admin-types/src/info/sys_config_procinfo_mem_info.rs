use std::collections::HashMap;

use crate::info::sys_config::MemInfo;
#[cfg(test)]
use crate::info::sys_config_procinfo::{get_mem_info, get_os_info};
use super::sysroot::sys_path;
pub(crate) fn mem_info(address: &str) -> MemInfo {
    let mut memory = MemInfo::default();
    memory.node_common.addr = address.to_string();
    // gopsutil mem.VirtualMemory / mem.SwapMemory on linux: /proc/meminfo (values in kB)
    let text = match std::fs::read_to_string(sys_path("/proc/meminfo")) {
        Ok(text) => text,
        Err(error) => {
            memory.node_common.error = error.to_string();
            return memory;
        }
    };
    let kv = parse_meminfo(&text);
    let lookup = |k: &str| kv.get(k).copied().unwrap_or(0);
    let total = lookup("MemTotal");
    let free = lookup("MemFree");
    let buffers = lookup("Buffers");
    let cached = lookup("Cached") + lookup("SReclaimable"); // gopsutil: Cached + SReclaimable
    let cached = cached.saturating_sub(lookup("ShmemFreeable"));
    memory.total = total;
    memory.free = free;
    memory.buffers = buffers;
    memory.cache = lookup("Cached");
    memory.shared = lookup("Shmem");
    memory.available = if kv.contains_key("MemAvailable") { lookup("MemAvailable") } else { free + buffers + cached };
    memory.used = total.saturating_sub(free).saturating_sub(buffers).saturating_sub(cached);
    memory.swap_space_total = lookup("SwapTotal");
    memory.swap_space_free = lookup("SwapFree");
    // Limit stores the cgroup limit when configured and smaller than Total, otherwise Total
    memory.limit = cgroup_memory_limit(total);
    memory
}

// parseMeminfo reads the "Key: value kB" lines of /proc/meminfo into bytes.
fn parse_meminfo(text: &str) -> HashMap<&str, u64> {
    let mut kv: HashMap<&str, u64> = HashMap::new();
    for line in text.lines() {
        if let Some((k, rest)) = line.split_once(':') {
            let value = rest.trim().trim_end_matches("kB").trim();
            if let Ok(n) = value.parse::<u64>() {
                kv.insert(k.trim(), n * 1024);
            }
        }
    }
    kv
}

// cgroupMemoryLimit is the limit of the first cgroup memory file that exists when it is smaller than `total`,
// otherwise `total`.
fn cgroup_memory_limit(total: u64) -> u64 {
    for f in ["/sys/fs/cgroup/memory.max", "/sys/fs/cgroup/memory/memory.limit_in_bytes"] {
        let Ok(text) = std::fs::read_to_string(sys_path(f)) else { continue };
        return text.trim().parse::<u64>().ok().filter(|lim| *lim < total).unwrap_or(total);
    }
    total
}

#[cfg(test)]
#[path = "os_tests.rs"]
mod tests;
