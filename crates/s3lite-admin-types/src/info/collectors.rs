// madmin collectors (GetSysConfig, GetSysServices, GetSysErrors, GetProcInfo, GetNetInfo, GetPartitions and the
// cpufreq part of GetCPUs): the same sources as the reference (procfs, sysfs, ethtool ioctl, gopsutil), the same
// JSON shape.
use s3lite_time::Timestamp;
use crate::info::{SysService, SysServices, TimeInfo};
use crate::info::{CPUFreqStats, SysConfig};
use super::sysroot::sys_path;

pub(crate) type Res<T> = std::result::Result<T, String>;
use std::io;
use std::path::Path;

/// Error text as the reference prints a failed os call: `<op> <path>: <errno text>` with the errno text in
/// lower case.
pub fn wire_io_err(op: &str, path: &str, error: &io::Error) -> String {
    format!("{} {}: {}", op, path, wire_errno_text(error))
}

/// The errno text of a syscall error as the reference prints it (`no such file or directory`).
pub fn wire_errno_text(error: &io::Error) -> String {
    let text = error.to_string();
    let text = text.split(" (os error").next().unwrap_or("").to_string();
    let mut chars = text.chars();
    match chars.next() {
        Some(f) => f.to_lowercase().collect::<String>() + chars.as_str(),
        None => text,
    }
}

pub(crate) fn read_text(path: &str) -> Res<String> {
    std::fs::read_to_string(sys_path(path)).map_err(|error| wire_io_err("open", path, &error))
}

pub(crate) fn read_trim(path: &str) -> Option<String> {
    std::fs::read_to_string(sys_path(path)).ok().map(|text| text.trim().to_string())
}

pub(crate) fn skip_missing(error: &io::Error) -> bool {
    matches!(error.kind(), io::ErrorKind::NotFound | io::ErrorKind::PermissionDenied)
}

// ---- cpufreq (procfs sysfs.SystemCpufreq) --------------------------------------------------------------------------

const SYS_CPU: &str = "/sys/devices/system/cpu";

pub(crate) fn parse_cpu_range(line: &str) -> Res<Vec<u32>> {
    let mut out = Vec::new();
    for part in line.trim().split(',').filter(|part| !part.is_empty()) {
        let (lo, hi) = part.split_once('-').unwrap_or((part, part));
        let (lo, hi) = (lo.parse::<u32>(), hi.parse::<u32>());
        match (lo, hi) {
            (Ok(lo), Ok(hi)) if lo <= hi => out.extend(lo..=hi),
            _ => return Err(format!("invalid CPU range {part:?}")),
        }
    }
    Ok(out)
}

/// filepath.Glob("devices/system/cpu/cpu[0-9]*"): lexical order.
fn glob_cpus() -> Vec<String> {
    let mut names: Vec<String> = std::fs::read_dir(sys_path(SYS_CPU))
        .map(|directory| directory.filter_map(std::result::Result::ok).map(|entry| entry.file_name().to_string_lossy().to_string()).collect())
        .unwrap_or_default();
    names.retain(|n| n.strip_prefix("cpu").is_some_and(|rest| rest.starts_with(|character: char| character.is_ascii_digit())));
    names.sort();
    names
}

pub(crate) fn read_uint_opt(path: &str) -> Res<Option<u64>> {
    match std::fs::read_to_string(sys_path(path)) {
        Ok(text) => text.trim().parse::<u64>().map(Some).map_err(|error| format!("strconv.ParseUint: {error}")),
        Err(error) if skip_missing(&error) => Ok(None),
        Err(error) => Err(wire_io_err("open", path, &error)),
    }
}

/// util.SysReadFile: any error (also a missing file) is an error.
fn sys_read(path: &str) -> Res<String> {
    std::fs::read_to_string(sys_path(path)).map(|text| text.trim().to_string()).map_err(|error| wire_io_err("open", path, &error))
}

/// The counters of a cpufreq directory (optional) and its text files (required), in the order of `CPUFreqStats`.
const CPUFREQ_COUNTERS: [&str; 7] = ["cpuinfo_cur_freq", "cpuinfo_max_freq", "cpuinfo_min_freq", "cpuinfo_transition_latency", "scaling_cur_freq", "scaling_max_freq", "scaling_min_freq"];
const CPUFREQ_TEXTS: [&str; 5] = ["scaling_available_governors", "scaling_driver", "scaling_governor", "related_cpus", "scaling_setspeed"];

fn parse_cpufreq(directory: &str) -> Res<CPUFreqStats> {
    let uints: Vec<Option<u64>> = CPUFREQ_COUNTERS.iter().map(|file| read_uint_opt(&format!("{directory}/{file}"))).collect::<Res<_>>()?;
    let mut strings: Vec<String> = CPUFREQ_TEXTS.iter().map(|file| sys_read(&format!("{directory}/{file}"))).collect::<Res<_>>()?;
    strings.reverse();
    let mut next_string = || strings.pop().unwrap_or_default();
    Ok(CPUFreqStats {
        cpuinfo_current_frequency: uints[0],
        cpuinfo_maximum_frequency: uints[1],
        cpuinfo_minimum_frequency: uints[2],
        cpuinfo_transition_latency: uints[3],
        scaling_current_frequency: uints[4],
        scaling_maximum_frequency: uints[5],
        scaling_minimum_frequency: uints[6],
        available_governors: next_string(),
        driver: next_string(),
        governor: next_string(),
        related_cpus: next_string(),
        set_speed: next_string(),
        ..Default::default()
    })
}

/// getCPUFreqStats: one entry per online CPU; CPUs without a cpufreq directory stay zero valued.
pub fn get_cpu_freq_stats() -> Res<Vec<CPUFreqStats>> {
    let offline = read_text(&format!("{SYS_CPU}/offline"))?;
    let offline = if offline.trim().is_empty() { Vec::new() } else { parse_cpu_range(&offline)? };
    let cpus: Vec<String> = glob_cpus()
        .into_iter()
        .filter(|cpu_name| cpu_name[3..].parse::<u32>().map_or(true, |n| !offline.contains(&n)))
        .collect();
    let mut out = vec![CPUFreqStats::default(); cpus.len()];
    for (i, cpu) in cpus.iter().enumerate() {
        let directory = format!("{SYS_CPU}/{cpu}/cpufreq");
        if !Path::new(&sys_path(&directory)).exists() {
            continue;
        }
        out[i] = parse_cpufreq(&directory)?;
        out[i].name = cpu[3..].to_string();
    }
    if out.is_empty() {
        return Err("could not find any cpufreq files: file does not exist".to_string());
    }
    Ok(out)
}

// ---- sys config / services / errors ---------------------------------------------------------------------------------

pub const SYS_ERR_AUDIT_ENABLED: &str = "audit is enabled";
pub const SYS_ERR_UPDATEDB_INSTALLED: &str = "updatedb is installed";
pub const SRV_SE_LINUX: &str = "selinux";
pub(crate) const SRV_NOT_INSTALLED: &str = "not-installed";

pub(crate) fn open_files_soft_limit() -> Res<u64> {
    let text = read_text("/proc/self/limits")?;
    let line = text.lines().find(|line| line.starts_with("Max open files")).ok_or("couldn't parse limits")?;
    let soft = line["Max open files".len()..].split_whitespace().next().unwrap_or("");
    if soft == "unlimited" {
        return Ok(u64::MAX);
    }
    soft.parse::<u64>().map_err(|error| format!("strconv.ParseUint: {error}"))
}

fn capture_thp(configs: &mut serde_json::Map<String, serde_json::Value>, path: &str, name: &str) {
    match std::fs::read_to_string(sys_path(path)) {
        Ok(text) => configs.insert(name.to_string(), text.trim().into()),
        Err(error) => configs.insert(format!("{name}_error"), wire_io_err("open", path, &error).into()),
    };
}

fn thp_configs() -> serde_json::Value {
    let mut map = serde_json::Map::new();
    capture_thp(&mut map, "/sys/kernel/mm/transparent_hugepage/enabled", "enabled");
    capture_thp(&mut map, "/sys/kernel/mm/transparent_hugepage/defrag", "defrag");
    capture_thp(&mut map, "/sys/kernel/mm/transparent_hugepage/khugepaged/max_ptes_none", "max_ptes_none");
    map.into()
}

/// filepath.Glob("/sys/fs/xfs/*/error/metadata/*/max_retries")
fn xfs_max_retries_files() -> Vec<String> {
    let mut files: Vec<String> = Vec::new();
    for fs in std::fs::read_dir(sys_path("/sys/fs/xfs")).into_iter().flatten().flatten() {
        let metadata = fs.path().join("error/metadata");
        for kind in std::fs::read_dir(metadata).into_iter().flatten().flatten() {
            files.push(kind.path().join("max_retries").to_string_lossy().to_string());
        }
    }
    files.sort();
    files
}

fn xfs_error_configs() -> Option<serde_json::Value> {
    let files = xfs_max_retries_files();
    let mut configs = Vec::new();
    let mut error = String::new();
    for f in files.into_iter().filter(|f| Path::new(f).exists()) {
        match read_text(&f).and_then(|text| text.trim().parse::<i64>().map_err(|error| format!("strconv.Atoi: {error}"))) {
            Ok(n) => configs.push(serde_json::json!({"config_file": f, "max_retries": n})),
            Err(read_error) => {
                error = read_error;
                break;
            }
        }
    }
    if configs.is_empty() && error.is_empty() {
        return None;
    }
    let mut object = serde_json::Map::new();
    if !configs.is_empty() {
        object.insert("configs".into(), configs.into());
    }
    if !error.is_empty() {
        object.insert("error".into(), error.into());
    }
    Some(object.into())
}

/// The time zone name: `$TZ`, UTC when unset or empty.
pub(crate) fn zone_name(tz: Option<String>) -> String {
    tz.filter(|z| !z.is_empty()).unwrap_or_else(|| "UTC".to_string())
}

fn time_info() -> serde_json::Value {
    let ti = TimeInfo { current_time: Timestamp::now(), roundtrip_duration: 0, time_zone: zone_name(std::env::var("TZ").ok()) };
    serde_json::to_value(ti).unwrap_or_default()
}

pub(crate) fn append_err(current: &mut String, message: String) {
    if current.is_empty() {
        *current = message;
    } else {
        *current = format!("{current}, {message}");
    }
}

/// GetSysConfig returns config values from the system (only those affecting s3.lite performance)
pub async fn get_sys_config<C: ?Sized>(_ctx: &C, address: &str) -> SysConfig {
    sys_config(address)
}

fn sys_config(address: &str) -> SysConfig {
    let mut sc = SysConfig::default();
    sc.node_common.addr = address.to_string();
    match open_files_soft_limit() {
        Ok(n) => drop(sc.config.insert("rlimit-max".into(), n.into())),
        Err(error) => sc.node_common.error = format!("rlimit: {error}"),
    }
    sc.config.insert("time-info".into(), time_info());
    if let Some(x) = xfs_error_configs() {
        sc.config.insert("xfs-error-config".into(), x);
    }
    sc.config.insert("thp-config".into(), thp_configs());
    match read_text("/proc/cmdline") {
        Ok(text) => drop(sc.config.insert("proc-cmdline".into(), text.split_whitespace().collect::<Vec<_>>().into())),
        Err(error) => append_err(&mut sc.node_common.error, format!("proc-cmdline: {error}")),
    }
    sc
}

fn selinux_service() -> Res<SysService> {
    let mut ss = SysService { name: SRV_SE_LINUX.to_string(), ..Default::default() };
    let text = match std::fs::read_to_string(sys_path("/etc/selinux/config")) {
        Ok(text) => text,
        Err(error) if error.kind() == io::ErrorKind::NotFound => {
            ss.status = SRV_NOT_INSTALLED.to_string();
            return Ok(ss);
        }
        Err(error) => return Err(wire_io_err("open", "/etc/selinux/config", &error)),
    };
    for line in text.lines() {
        if let Some(("SELINUX", value)) = line.trim().split_once('=') {
            ss.status = value.to_string();
            return Ok(ss);
        }
    }
    Ok(ss)
}

/// GetSysServices returns info of sys services that affect s3.lite
pub async fn get_sys_services<C: ?Sized>(_ctx: &C, address: &str) -> SysServices {
    sys_services(address)
}

fn sys_services(address: &str) -> SysServices {
    let mut ss = SysServices::default();
    ss.node_common.addr = address.to_string();
    match selinux_service() {
        Ok(service) => ss.services.push(service),
        Err(error) => ss.node_common.error = error,
    }
    ss
}
