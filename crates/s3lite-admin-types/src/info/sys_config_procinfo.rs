use serde::Deserialize;
use std::collections::HashMap;
use serde::Serialize;
use crate::info::macro_static_str_newtype::{is_false, is_zero_f64, is_zero_i32, is_zero_i64};
use crate::info::sys_config_procinfo_mem_info::mem_info;

use crate::info::collectors::get_cpu_freq_stats;
use crate::info::impl_timed_action::NodeInfo;
use crate::info::impl_timed_action_nodecommon::NodeCommon;
use crate::info::proc_info::{
    IOCountersStat, MemoryInfoStat, MemoryMapsStat, NumCtxSwitchesStat, PageFaultsStat,
    ProcTimesStat,
};
use crate::info::sys_config::{CPU, CPUs, HostInfoStat, MemInfo, OSInfo};
use super::sysroot::sys_path;
/// ProcInfo contains current process's information.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ProcInfo {
    #[serde(flatten)]
    pub node_common: NodeCommon,
    #[serde(rename = "pid", skip_serializing_if = "is_zero_i32")]
    pub pid: i32,
    #[serde(rename = "is_background", skip_serializing_if = "is_false")]
    pub is_background: bool,
    #[serde(rename = "cpu_percent", skip_serializing_if = "is_zero_f64")]
    pub cpu_percent: f64,
    #[serde(rename = "children_pids", skip_serializing_if = "Vec::is_empty")]
    pub children_pi_ds: Vec<i32>,
    #[serde(rename = "cmd_line", skip_serializing_if = "String::is_empty")]
    pub cmd_line: String,
    #[serde(rename = "num_connections", skip_serializing_if = "is_zero_i64")]
    pub num_connections: i64,
    #[serde(rename = "create_time", skip_serializing_if = "is_zero_i64")]
    pub create_time: i64,
    #[serde(rename = "cwd", skip_serializing_if = "String::is_empty")]
    pub cwd: String,
    #[serde(rename = "exec_path", skip_serializing_if = "String::is_empty")]
    pub exec_path: String,
    #[serde(rename = "gids", skip_serializing_if = "Vec::is_empty")]
    pub gi_ds: Vec<i32>,
    // omitempty has no effect on a struct: always written
    #[serde(rename = "iocounters")]
    pub io_counters: IOCountersStat,
    #[serde(rename = "is_running", skip_serializing_if = "is_false")]
    pub is_running: bool,
    #[serde(rename = "mem_info")]
    pub mem_info: MemoryInfoStat,
    #[serde(rename = "mem_maps", skip_serializing_if = "Vec::is_empty")]
    pub mem_maps: Vec<MemoryMapsStat>,
    #[serde(rename = "mem_percent", skip_serializing_if = "is_zero_f32")]
    pub mem_percent: f32,
    #[serde(rename = "name", skip_serializing_if = "String::is_empty")]
    pub name: String,
    #[serde(rename = "nice", skip_serializing_if = "is_zero_i32")]
    pub nice: i32,
    #[serde(rename = "num_ctx_switches")]
    pub num_ctx_switches: NumCtxSwitchesStat,
    #[serde(rename = "num_fds", skip_serializing_if = "is_zero_i32")]
    pub num_f_ds: i32,
    #[serde(rename = "num_threads", skip_serializing_if = "is_zero_i32")]
    pub num_threads: i32,
    #[serde(rename = "page_faults")]
    pub page_faults: PageFaultsStat,
    #[serde(rename = "ppid", skip_serializing_if = "is_zero_i32")]
    pub ppid: i32,
    #[serde(rename = "status", skip_serializing_if = "String::is_empty")]
    pub status: String,
    #[serde(rename = "tgid", skip_serializing_if = "is_zero_i32")]
    pub tgid: i32,
    #[serde(rename = "times")]
    pub times: ProcTimesStat,
    #[serde(rename = "uids", skip_serializing_if = "Vec::is_empty")]
    pub ui_ds: Vec<i32>,
    #[serde(rename = "username", skip_serializing_if = "String::is_empty")]
    pub username: String,
}
impl_node_info!(ProcInfo);

fn is_zero_f32(value: &f32) -> bool {
    *value == 0.0
}

/// NetSettings - rx/tx settings of an interface
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct NetSettings {
    // hardware capacity
    #[serde(rename = "rx_max_pending")]
    pub rx_max_pending: u32,
    #[serde(rename = "tx_max_pending")]
    pub tx_max_pending: u32,
    #[serde(rename = "max_combined")]
    pub max_combined: u32,
    // configured limits
    #[serde(rename = "rx_pending")]
    pub rx_pending: u32,
    #[serde(rename = "tx_pending")]
    pub tx_pending: u32,
    #[serde(rename = "combined_count")]
    pub combined_count: u32,
}

/// NetInfo contains information about a network inerface
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct NetInfo {
    #[serde(flatten)]
    pub node_common: NodeCommon,
    #[serde(rename = "interface", skip_serializing_if = "String::is_empty")]
    pub interface: String,
    #[serde(rename = "driver", skip_serializing_if = "String::is_empty")]
    pub driver: String,
    #[serde(rename = "firmware_version", skip_serializing_if = "String::is_empty")]
    pub firmware_version: String,
    #[serde(rename = "settings", skip_serializing_if = "Option::is_none")]
    pub settings: Option<NetSettings>,
}
impl_node_info!(NetInfo);

// --- local collectors (admin_types.Get*). TODO(port): fill from gopsutil equivalents; only the basics are populated.

/// GetCPUs returns system's all CPU information (gopsutil cpu.Info on linux: /proc/cpuinfo, one entry per physical id).
pub async fn get_cp_us<C: ?Sized>(_ctx: &C, address: &str) -> CPUs {
    cpus(address)
}

fn cpus(address: &str) -> CPUs {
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
