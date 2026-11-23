use std::time::Duration as StdDuration;
use crate::logger::{
    LOG_KIND_ALL, LOG_KIND_APPLICATION, LOG_KIND_ERROR, LOG_KIND_EVENT, LOG_KIND_FATAL,
    LOG_KIND_INFO, LOG_KIND_SRV, LOG_KIND_WARNING, LOG_MASK_ALL, LOG_MASK_APPLICATION,
    LOG_MASK_ERROR, LOG_MASK_EVENT, LOG_MASK_FATAL, LOG_MASK_INFO, LOG_MASK_SRV, LOG_MASK_WARNING,
    LogKind, LogMask,
};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use crate::misc::TargetIDStatus;
use s3lite_time::Timestamp;
use crate::info::sysroot::sys_path;
use std::io;
use std::path::Path;
use crate::info::parse_read::{cgroup_memory_limit, get_cpu_freq_stats, parse_meminfo};
use crate::info::backend_disks::BackendDisks;
use crate::info::cpu::CPU;
use crate::info::cp_us::CPUs;
use crate::info::host_info_stat::HostInfoStat;
use crate::info::os_info::OSInfo;
use crate::info::mem_info::MemInfo;

pub(crate) fn is_zero_i64(value: &i64) -> bool {
    *value == 0
}

pub(crate) fn is_zero_i32(value: &i32) -> bool {
    *value == 0
}

pub(super) fn is_zero_u64(value: &u64) -> bool {
    *value == 0
}

pub(super) fn is_zero_u32(value: &u32) -> bool {
    *value == 0
}

pub(super) fn is_zero_f64(value: &f64) -> bool {
    *value == 0.0
}

pub(super) fn is_false(value: &bool) -> bool {
    !*value
}

// Go nil slices / maps marshal as `null`, empty-but-allocated ones as `[]` / `{}`; the Rust values cannot tell them
// apart, so these fields (nil in practice whenever they are empty) serialize as null.
pub(super) fn vec_null_if_empty<S: serde::Serializer>(value: &Vec<i32>, serializer: S) -> std::result::Result<S::Ok, S::Error> {
    if value.is_empty() { serializer.serialize_none() } else { serde::Serialize::serialize(value, serializer) }
}

pub(super) fn vec_null_ok<'de, D: serde::Deserializer<'de>>(deserializer: D) -> std::result::Result<Vec<i32>, D::Error> {
    Ok(<Option<Vec<i32>> as serde::Deserialize>::deserialize(deserializer)?.unwrap_or_default())
}

pub(super) fn map_null_ok<'de, D: serde::Deserializer<'de>>(deserializer: D) -> std::result::Result<BackendDisks, D::Error> {
    Ok(<Option<BackendDisks> as serde::Deserialize>::deserialize(deserializer)?.unwrap_or_default())
}

pub(super) fn map_null_if_empty<S: serde::Serializer>(value: &BackendDisks, serializer: S) -> std::result::Result<S::Ok, S::Error> {
    if value.0.is_empty() { serializer.serialize_none() } else { serde::Serialize::serialize(value, serializer) }
}

pub(crate) fn is_zero_isize(value: &isize) -> bool {
    *value == 0
}

// encoding/json writes map keys sorted.
pub(super) fn sorted_json_map<S: serde::Serializer>(map: &HashMap<String, serde_json::Value>, serializer: S) -> std::result::Result<S::Ok, S::Error> {
    serializer.collect_map(map.iter().collect::<std::collections::BTreeMap<_, _>>())
}

pub(super) fn is_zero_f32(value: &f32) -> bool {
    *value == 0.0
}

// --- local collectors (admin_types.Get*). TODO(port): fill from gopsutil equivalents; only the basics are populated.

/// GetCPUs returns system's all CPU information (gopsutil cpu.Info on linux: /proc/cpuinfo, one entry per physical id).
pub async fn get_cp_us<C: ?Sized>(_ctx: &C, address: &str) -> CPUs {
    cpus(address)
}

pub(super) fn cpus(address: &str) -> CPUs {
    let mut cpus = CPUs::default();
    cpus.node_common.addr = address.to_string();
    let text = match std::fs::read_to_string(sys_path("/proc/cpuinfo")) {
        Ok(text) => text,
        Err(error) => {
            cpus.node_common.error = error.to_string();
            return cpus;
        }
    };
    cpus.cp_us = parse_cpu_info(&text);
    match get_cpu_freq_stats() {
        Ok(f) => cpus.cpu_freq_stats = f,
        Err(error) => cpus.node_common.error = error,
    }
    cpus
}

// parseCpuInfo reads /proc/cpuinfo: one entry per physical id, counting the cores of the processors that share it.
fn parse_cpu_info(text: &str) -> Vec<CPU> {
    let mut cpus: Vec<(String, CPU)> = Vec::new();
    for block in text.split("\n\n") {
        let mut kv: HashMap<String, String> = HashMap::new();
        for line in block.lines() {
            if let Some((k, value)) = line.split_once(':') {
                kv.insert(k.trim().to_string(), value.trim().to_string());
            }
        }
        if !kv.contains_key("processor") {
            continue;
        }
        let physical_id = kv.get("physical id").cloned().unwrap_or_default();
        if let Some((_, cpu)) = cpus.iter_mut().find(|(k, _)| *k == physical_id) {
            cpu.cores += 1;
            continue;
        }
        cpus.push((physical_id.clone(), cpu_of_block(&kv, physical_id)));
    }
    cpus.into_iter().map(|(_, value)| value).collect()
}

// cpuOfBlock is the first processor seen of a physical CPU.
fn cpu_of_block(kv: &HashMap<String, String>, physical_id: String) -> CPU {
    let lookup = |k: &str| kv.get(k).cloned().unwrap_or_default();
    let cache = lookup("cache size").split_whitespace().next().and_then(|x| x.parse::<i32>().ok()).unwrap_or(0);
    CPU {
        vendor_id: lookup("vendor_id"),
        family: lookup("cpu family"),
        model: lookup("model"),
        stepping: lookup("stepping").parse().unwrap_or(0),
        physical_id: physical_id,
        model_name: lookup("model name"),
        mhz: lookup("cpu MHz").parse().unwrap_or(0.0),
        cache_size: cache,
        flags: lookup("flags").split_whitespace().map(std::string::ToString::to_string).collect(),
        microcode: lookup("microcode"),
        cores: 1,
        ..Default::default()
    }
}

/// GetOSInfo returns linux only operating system's information (gopsutil host.Info).
pub async fn get_os_info<C: ?Sized>(_ctx: &C, address: &str) -> OSInfo {
    os_info(address)
}

// readTrimmed is the trimmed text of a file, empty when it cannot be read.
fn read_trimmed(f: &str) -> String {
    std::fs::read_to_string(sys_path(f)).map(|x| x.trim().to_string()).unwrap_or_default()
}

fn os_info(address: &str) -> OSInfo {
    let mut info = OSInfo::default();
    info.node_common.addr = address.to_string();
    let osr: HashMap<String, String> = std::fs::read_to_string(sys_path("/etc/os-release"))
        .unwrap_or_default()
        .lines()
        .filter_map(|line| line.split_once('='))
        .map(|(k, value)| (k.trim().to_string(), value.trim().trim_matches('"').trim_matches('\'').to_string()))
        .collect();
    let id = osr.get("ID").cloned().unwrap_or_default();
    let (vsys, vrole) = if std::path::Path::new(&sys_path("/.dockerenv")).exists() { ("docker", "guest") } else { ("", "") };
    let mut host_id = read_trimmed("/sys/class/dmi/id/product_uuid");
    if host_id.is_empty() {
        host_id = read_trimmed("/etc/machine-id");
    }
    info.info = HostInfoStat {
        hostname: read_trimmed("/proc/sys/kernel/hostname"),
        uptime: uptime_seconds(),
        boot_time: read_boot_time(),
        procs: process_count(),
        os: "linux".to_string(),
        platform_family: platform_family(&id).to_string(),
        platform: id,
        platform_version: osr.get("VERSION_ID").cloned().unwrap_or_default(),
        kernel_version: read_trimmed("/proc/sys/kernel/osrelease"),
        kernel_arch: kernel_arch(),
        virtualization_system: vsys.to_string(),
        virtualization_role: vrole.to_string(),
        host_id: host_id,
    };
    info
}

fn uptime_seconds() -> u64 {
    read_trimmed("/proc/uptime").split_whitespace().next().and_then(|x| x.parse::<f64>().ok()).unwrap_or(0.0) as u64
}

// platformFamily is the distribution family of an os-release ID.
fn platform_family(id: &str) -> &'static str {
    match id {
        "debian" | "ubuntu" | "linuxmint" | "raspbian" | "kali" => "debian",
        "fedora" => "fedora",
        "rhel" | "centos" | "rocky" | "almalinux" | "ol" | "amzn" => "rhel",
        "opensuse" | "opensuse-leap" | "sles" => "suse",
        "alpine" => "alpine",
        "arch" | "manjaro" => "arch",
        _ => "",
    }
}

// bootTime is the btime of /proc/stat (seconds since the epoch).
fn read_boot_time() -> u64 {
    let stat = std::fs::read_to_string(sys_path("/proc/stat")).unwrap_or_default();
    stat.lines().find(|line| line.starts_with("btime ")).and_then(|line| line[6..].trim().parse::<u64>().ok()).unwrap_or(0)
}

// processCount is the number of numeric entries of /proc.
fn process_count() -> u64 {
    let numeric = |entry: &std::fs::DirEntry| entry.file_name().to_string_lossy().bytes().all(|byte| byte.is_ascii_digit());
    std::fs::read_dir(sys_path("/proc")).map(|directory| directory.filter_map(std::result::Result::ok).filter(numeric).count() as u64).unwrap_or(0)
}

fn kernel_arch() -> String {
    let mut uts: libc::utsname = unsafe { std::mem::zeroed() };
    // uname(2) fails only for a pointer outside the address space; the zeroed structure then names no machine.
    let _status = unsafe { libc::uname(&mut uts) };
    unsafe { std::ffi::CStr::from_ptr(uts.machine.as_ptr()) }.to_string_lossy().to_string()
}

/// GetMemInfo returns system's RAM and swap information.
pub async fn get_mem_info<C: ?Sized>(_ctx: &C, address: &str) -> MemInfo {
    mem_info(address)
}

fn mem_info(address: &str) -> MemInfo {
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
