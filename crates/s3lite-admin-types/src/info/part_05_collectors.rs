// madmin-go health.go collectors (GetSysConfig, GetSysServices, GetSysErrors, GetProcInfo, GetNetInfo, GetPartitions
// and the cpufreq part of GetCPUs): the same sources as Go (procfs, sysfs, ethtool ioctl, gopsutil), the same
// JSON shape.
use s3lite_time::Timestamp;
use super::*;
use super::sysroot::p;

type Res<T> = std::result::Result<T, String>;
use std::io;
use std::path::Path;

/// Error text as Go prints a failed os call: `<op> <path>: <errno text>` with the errno text in lower case.
pub fn go_io_err(op: &str, path: &str, e: &io::Error) -> String {
    format!("{} {}: {}", op, path, go_errno_text(e))
}

/// The errno text of a syscall error as Go prints it (`no such file or directory`).
pub fn go_errno_text(e: &io::Error) -> String {
    let s = e.to_string();
    let s = s.split(" (os error").next().unwrap_or("").to_string();
    let mut c = s.chars();
    match c.next() {
        Some(f) => f.to_lowercase().collect::<String>() + c.as_str(),
        None => s,
    }
}

fn read_text(path: &str) -> Res<String> {
    std::fs::read_to_string(p(path)).map_err(|e| go_io_err("open", path, &e))
}

fn read_trim(path: &str) -> Option<String> {
    std::fs::read_to_string(p(path)).ok().map(|s| s.trim().to_string())
}

fn skip_missing(e: &io::Error) -> bool {
    matches!(e.kind(), io::ErrorKind::NotFound | io::ErrorKind::PermissionDenied)
}

// ---- cpufreq (procfs sysfs.SystemCpufreq) --------------------------------------------------------------------------

const SYS_CPU: &str = "/sys/devices/system/cpu";

fn parse_cpu_range(line: &str) -> Res<Vec<u32>> {
    let mut out = Vec::new();
    for part in line.trim().split(',').filter(|p| !p.is_empty()) {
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
    let mut v: Vec<String> = std::fs::read_dir(p(SYS_CPU))
        .map(|d| d.filter_map(std::result::Result::ok).map(|e| e.file_name().to_string_lossy().to_string()).collect())
        .unwrap_or_default();
    v.retain(|n| n.strip_prefix("cpu").is_some_and(|r| r.starts_with(|c: char| c.is_ascii_digit())));
    v.sort();
    v
}

fn read_uint_opt(path: &str) -> Res<Option<u64>> {
    match std::fs::read_to_string(p(path)) {
        Ok(t) => t.trim().parse::<u64>().map(Some).map_err(|e| format!("strconv.ParseUint: {e}")),
        Err(e) if skip_missing(&e) => Ok(None),
        Err(e) => Err(go_io_err("open", path, &e)),
    }
}

/// util.SysReadFile: any error (also a missing file) is an error.
fn sys_read(path: &str) -> Res<String> {
    std::fs::read_to_string(p(path)).map(|s| s.trim().to_string()).map_err(|e| go_io_err("open", path, &e))
}

fn parse_cpufreq(directory: &str) -> Res<CPUFreqStats> {
    let u = |f: &str| read_uint_opt(&format!("{directory}/{f}"));
    let s = |f: &str| sys_read(&format!("{directory}/{f}"));
    Ok(CPUFreqStats {
        cpuinfo_current_frequency: u("cpuinfo_cur_freq")?,
        cpuinfo_maximum_frequency: u("cpuinfo_max_freq")?,
        cpuinfo_minimum_frequency: u("cpuinfo_min_freq")?,
        cpuinfo_transition_latency: u("cpuinfo_transition_latency")?,
        scaling_current_frequency: u("scaling_cur_freq")?,
        scaling_maximum_frequency: u("scaling_max_freq")?,
        scaling_minimum_frequency: u("scaling_min_freq")?,
        available_governors: s("scaling_available_governors")?,
        driver: s("scaling_driver")?,
        governor: s("scaling_governor")?,
        related_cpus: s("related_cpus")?,
        set_speed: s("scaling_setspeed")?,
        ..Default::default()
    })
}

/// getCPUFreqStats: one entry per online CPU; CPUs without a cpufreq directory stay zero valued (as in Go).
pub fn get_cpu_freq_stats() -> Res<Vec<CPUFreqStats>> {
    let offline = read_text(&format!("{SYS_CPU}/offline"))?;
    let offline = if offline.trim().is_empty() { Vec::new() } else { parse_cpu_range(&offline)? };
    let cpus: Vec<String> = glob_cpus()
        .into_iter()
        .filter(|c| c[3..].parse::<u32>().map_or(true, |n| !offline.contains(&n)))
        .collect();
    let mut out = vec![CPUFreqStats::default(); cpus.len()];
    for (i, cpu) in cpus.iter().enumerate() {
        let directory = format!("{SYS_CPU}/{cpu}/cpufreq");
        if !Path::new(&p(&directory)).exists() {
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

fn open_files_soft_limit() -> Res<u64> {
    let text = read_text("/proc/self/limits")?;
    let line = text.lines().find(|l| l.starts_with("Max open files")).ok_or("couldn't parse limits")?;
    let soft = line["Max open files".len()..].split_whitespace().next().unwrap_or("");
    if soft == "unlimited" {
        return Ok(u64::MAX);
    }
    soft.parse::<u64>().map_err(|e| format!("strconv.ParseUint: {e}"))
}

fn capture_thp(configs: &mut serde_json::Map<String, serde_json::Value>, path: &str, name: &str) {
    match std::fs::read_to_string(p(path)) {
        Ok(t) => configs.insert(name.to_string(), t.trim().into()),
        Err(e) => configs.insert(format!("{name}_error"), go_io_err("open", path, &e).into()),
    };
}

fn thp_configs() -> serde_json::Value {
    let mut m = serde_json::Map::new();
    capture_thp(&mut m, "/sys/kernel/mm/transparent_hugepage/enabled", "enabled");
    capture_thp(&mut m, "/sys/kernel/mm/transparent_hugepage/defrag", "defrag");
    capture_thp(&mut m, "/sys/kernel/mm/transparent_hugepage/khugepaged/max_ptes_none", "max_ptes_none");
    m.into()
}

/// filepath.Glob("/sys/fs/xfs/*/error/metadata/*/max_retries")
fn xfs_max_retries_files() -> Vec<String> {
    let mut files: Vec<String> = Vec::new();
    for fs in std::fs::read_dir(p("/sys/fs/xfs")).into_iter().flatten().flatten() {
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
        match read_text(&f).and_then(|t| t.trim().parse::<i64>().map_err(|e| format!("strconv.Atoi: {e}"))) {
            Ok(n) => configs.push(serde_json::json!({"config_file": f, "max_retries": n})),
            Err(e) => {
                error = e;
                break;
            }
        }
    }
    if configs.is_empty() && error.is_empty() {
        return None;
    }
    let mut o = serde_json::Map::new();
    if !configs.is_empty() {
        o.insert("configs".into(), configs.into());
    }
    if !error.is_empty() {
        o.insert("error".into(), error.into());
    }
    Some(o.into())
}

/// The time zone name: `$TZ`, UTC when unset or empty.
fn zone_name(tz: Option<String>) -> String {
    tz.filter(|z| !z.is_empty()).unwrap_or_else(|| "UTC".to_string())
}

fn time_info() -> serde_json::Value {
    let ti = TimeInfo { current_time: Timestamp::now(), roundtrip_duration: 0, time_zone: zone_name(std::env::var("TZ").ok()) };
    serde_json::to_value(ti).unwrap_or_default()
}

fn append_err(current: &mut String, message: String) {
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
        Err(e) => sc.node_common.error = format!("rlimit: {e}"),
    }
    sc.config.insert("time-info".into(), time_info());
    if let Some(x) = xfs_error_configs() {
        sc.config.insert("xfs-error-config".into(), x);
    }
    sc.config.insert("thp-config".into(), thp_configs());
    match read_text("/proc/cmdline") {
        Ok(t) => drop(sc.config.insert("proc-cmdline".into(), t.split_whitespace().collect::<Vec<_>>().into())),
        Err(e) => append_err(&mut sc.node_common.error, format!("proc-cmdline: {e}")),
    }
    sc
}

fn selinux_service() -> Res<SysService> {
    let mut ss = SysService { name: SRV_SE_LINUX.to_string(), ..Default::default() };
    let text = match std::fs::read_to_string(p("/etc/selinux/config")) {
        Ok(t) => t,
        Err(e) if e.kind() == io::ErrorKind::NotFound => {
            ss.status = SRV_NOT_INSTALLED.to_string();
            return Ok(ss);
        }
        Err(e) => return Err(go_io_err("open", "/etc/selinux/config", &e)),
    };
    for line in text.lines() {
        if let Some(("SELINUX", v)) = line.trim().split_once('=') {
            ss.status = v.to_string();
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
        Ok(s) => ss.services.push(s),
        Err(e) => ss.node_common.error = e,
    }
    ss
}

fn kauditd_running() -> Res<bool> {
    let directory = std::fs::read_dir(p("/proc")).map_err(|e| go_io_err("open", "/proc", &e))?;
    for e in directory.flatten() {
        let name = e.file_name().to_string_lossy().to_string();
        let comm = read_trim(&format!("/proc/{name}/comm"));
        if name.bytes().all(|b| b.is_ascii_digit()) && comm.as_deref() == Some("kauditd") {
            return Ok(true);
        }
    }
    Ok(false)
}

/// Audit is enabled if either `audit=1` is present in /proc/cmdline or the `kauditd` process is running
fn audit_enabled() -> Res<bool> {
    if read_text("/proc/cmdline")?.contains("audit=1") {
        return Ok(true);
    }
    kauditd_running()
}

/// Whether `bin` is a file in one of the `:` separated directories.
fn in_dirs(dirs: &str, bin: &str) -> bool {
    dirs.split(':').any(|d| Path::new(d).join(bin).is_file())
}

/// GetSysErrors returns issues in system setup/config
pub async fn get_sys_errors<C: ?Sized>(_ctx: &C, address: &str) -> SysErrors {
    sys_errors(address, &std::env::var("PATH").unwrap_or_default())
}

/// The system errors of a node whose executables are looked up in the `:` separated `path_dirs`.
fn sys_errors(address: &str, path_dirs: &str) -> SysErrors {
    let mut se = SysErrors::default();
    se.node_common.addr = address.to_string();
    match audit_enabled() {
        Err(e) => se.node_common.error = format!("audit: {e}"),
        Ok(true) => se.errors.push(SYS_ERR_AUDIT_ENABLED.to_string()),
        Ok(false) => {}
    }
    if in_dirs(path_dirs, "updatedb") {
        se.errors.push(SYS_ERR_UPDATEDB_INSTALLED.to_string());
    }
    se
}

// ---- partitions (gopsutil disk.Partitions / disk.Usage + udev drive info) -----------------------------------------

use super::part_07_fs_types::FS_TYPE_MAP;

fn fs_type_name(f_type: i64) -> String {
    FS_TYPE_MAP.iter().find(|(m, _)| *m == f_type).map(|(_, n)| n.to_string()).unwrap_or_default()
}

fn unescape_fstab(text: &str) -> String {
    text.replace("\\040", " ").replace("\\011", "\t").replace("\\012", "\n").replace("\\134", "\\")
}

struct MountEntry {
    device: String,
    mountpoint: String,
    fstype: String,
    opts: Vec<String>,
}

/// One line of /proc/1/mountinfo, the way gopsutil reads it.
fn parse_mountinfo(line: &str) -> Option<MountEntry> {
    let (left, right) = line.split_once(" - ")?;
    let l: Vec<&str> = left.split_whitespace().collect();
    let r: Vec<&str> = right.split_whitespace().collect();
    if l.len() < 6 || r.len() < 2 {
        return None;
    }
    let mut options: Vec<String> = l[5].split(',').map(std::string::ToString::to_string).collect();
    if !l[3].is_empty() && l[3] != "/" {
        options.push("bind".to_string());
    }
    Some(MountEntry { device: r[1].to_string(), mountpoint: unescape_fstab(l[4]), fstype: r[0].to_string(), opts: options })
}

fn read_mounts() -> Res<Vec<MountEntry>> {
    let text = read_text("/proc/1/mountinfo").or_else(|_| read_text("/proc/self/mountinfo"))?;
    Ok(text.lines().filter_map(parse_mountinfo).collect())
}

/// Entries of /proc/filesystems without `nodev`: the physical file systems.
fn physical_filesystems() -> Res<Vec<String>> {
    let t = read_text("/proc/filesystems")?;
    Ok(t.lines().filter(|l| !l.starts_with("nodev")).map(|l| l.trim().to_string()).collect())
}

struct Usage {
    fstype: String,
    total: u64,
    free: u64,
    inodes_total: u64,
    inodes_free: u64,
}

fn disk_usage(path: &str) -> Res<Usage> {
    let c = std::ffi::CString::new(path).map_err(|e| e.to_string())?;
    let mut state: libc::statfs = unsafe { std::mem::zeroed() };
    if unsafe { libc::statfs(c.as_ptr(), &mut state) } != 0 {
        return Err(go_errno_text(&io::Error::last_os_error()));
    }
    let bs = state.f_bsize as u64;
    Ok(Usage {
        fstype: fs_type_name(state.f_type as i64),
        total: state.f_blocks as u64 * bs,
        free: state.f_bavail as u64 * bs,
        inodes_total: state.f_files as u64,
        inodes_free: state.f_ffree as u64,
    })
}

struct DriveHw {
    model: String,
    revision: String,
    major: u32,
    minor: u32,
}

/// getDriveHwInfo: major:minor from /sys/class/block, model / revision from the udev database.
fn drive_hw_info(device: &str) -> DriveHw {
    let mut hw = DriveHw { model: String::new(), revision: String::new(), major: 0, minor: 0 };
    let name = device.replace("/dev/", "");
    let Some(mm) = read_trim(&format!("/sys/class/block/{name}/dev")) else { return hw };
    let (maj, min) = mm.split_once(':').unwrap_or((&mm, ""));
    hw.major = maj.parse().unwrap_or(0);
    hw.minor = min.parse().unwrap_or(0);
    let data = std::fs::read_to_string(p(&format!("/run/udev/data/b{mm}"))).unwrap_or_default();
    for l in data.lines() {
        match l.split_once('=') {
            Some(("E:ID_MODEL", v)) => hw.model = v.to_string(),
            Some(("E:ID_REVISION", v)) => hw.revision = v.to_string(),
            _ => {}
        }
        if !hw.model.is_empty() && !hw.revision.is_empty() {
            break;
        }
    }
    hw
}

fn partition_of(m: &MountEntry) -> Partition {
    let usage = match disk_usage(&m.mountpoint) {
        Ok(u) => u,
        Err(e) => return Partition { device: m.device.clone(), error: e, ..Default::default() },
    };
    let hw = if m.device.starts_with("/dev/") && !m.device.starts_with("/dev/loop") {
        drive_hw_info(&m.device)
    } else {
        DriveHw { model: String::new(), revision: String::new(), major: 0, minor: 0 }
    };
    Partition {
        device: m.device.clone(),
        major: hw.major,
        minor: hw.minor,
        model: hw.model,
        revision: hw.revision,
        mountpoint: m.mountpoint.clone(),
        fs_type: m.fstype.clone(),
        mount_options: m.opts.join(","),
        mount_fs_type: usage.fstype,
        space_total: usage.total,
        space_free: usage.free,
        inode_total: usage.inodes_total,
        inode_free: usage.inodes_free,
        ..Default::default()
    }
}

/// GetPartitions returns all disk partitions information of a node running linux only operating system.
pub async fn get_partitions<C: ?Sized>(_ctx: &C, address: &str) -> Partitions {
    partitions(address)
}

fn partitions(address: &str) -> Partitions {
    let mut p = Partitions::default();
    p.node_common.addr = address.to_string();
    let parts = read_mounts().and_then(|m| physical_filesystems().map(|fs| (m, fs)));
    match parts {
        Err(e) => p.node_common.error = e,
        Ok((mounts, fs)) => {
            for m in mounts.iter().filter(|m| m.device != "none" && fs.contains(&m.fstype)) {
                p.partitions.push(partition_of(m));
            }
        }
    }
    p
}

// ---- network interface (safchain/ethtool) ---------------------------------------------------------------------------

const SIOCETHTOOL: libc::c_ulong = 0x8946;
const ETHTOOL_GDRVINFO: u32 = 0x03;
const ETHTOOL_GRINGPARAM: u32 = 0x10;
const ETHTOOL_GCHANNELS: u32 = 0x3c;

#[repr(C)]
struct EthtoolDrvinfo {
    cmd: u32,
    driver: [u8; 32],
    version: [u8; 32],
    fw_version: [u8; 32],
    bus_info: [u8; 32],
    erom_version: [u8; 32],
    reserved1: [u8; 12],
    n_priv_flags: u32,
    n_stats: u32,
    testinfo_len: u32,
    eedump_len: u32,
    regdump_len: u32,
}

#[repr(C)]
#[derive(Default)]
struct EthtoolRing {
    cmd: u32,
    rx_max_pending: u32,
    rx_mini_max_pending: u32,
    rx_jumbo_max_pending: u32,
    tx_max_pending: u32,
    rx_pending: u32,
    rx_mini_pending: u32,
    rx_jumbo_pending: u32,
    tx_pending: u32,
}

#[repr(C)]
#[derive(Default)]
struct EthtoolChannels {
    cmd: u32,
    max_rx: u32,
    max_tx: u32,
    max_other: u32,
    max_combined: u32,
    rx_count: u32,
    tx_count: u32,
    other_count: u32,
    combined_count: u32,
}

#[repr(C)]
struct Ifreq {
    name: [u8; 16],
    data: *mut libc::c_void,
    pad: [u8; 16],
}

fn ethtool_ioctl<T>(fd: i32, iface: &str, request: &mut T) -> Res<()> {
    let mut ifr = Ifreq { name: [0; 16], data: request as *mut T as *mut libc::c_void, pad: [0; 16] };
    if iface.len() >= 16 {
        return Err("name too long".to_string());
    }
    ifr.name[..iface.len()].copy_from_slice(iface.as_bytes());
    if unsafe { libc::ioctl(fd, SIOCETHTOOL, &mut ifr as *mut Ifreq) } < 0 {
        return Err(go_errno_text(&io::Error::last_os_error()));
    }
    Ok(())
}

fn cstr(bytes: &[u8]) -> String {
    let end = bytes.iter().position(|c| *c == 0).unwrap_or(bytes.len());
    String::from_utf8_lossy(&bytes[..end]).to_string()
}

/// The three ethtool queries of the collector: ioctls on a socket in production, canned answers in the tests.
trait Ethtool {
    fn drvinfo(&self, iface: &str) -> Res<EthtoolDrvinfo>;
    fn ring(&self, iface: &str) -> Res<EthtoolRing>;
    fn channels(&self, iface: &str) -> Res<EthtoolChannels>;
}

/// An AF_INET datagram socket the ethtool ioctls are issued on.
struct IoctlSocket(i32);

impl Ethtool for IoctlSocket {
    fn drvinfo(&self, iface: &str) -> Res<EthtoolDrvinfo> {
        let mut di: EthtoolDrvinfo = unsafe { std::mem::zeroed() };
        di.cmd = ETHTOOL_GDRVINFO;
        ethtool_ioctl(self.0, iface, &mut di)?;
        Ok(di)
    }

    fn ring(&self, iface: &str) -> Res<EthtoolRing> {
        let mut ring = EthtoolRing { cmd: ETHTOOL_GRINGPARAM, ..Default::default() };
        ethtool_ioctl(self.0, iface, &mut ring).and(Ok(ring))
    }

    fn channels(&self, iface: &str) -> Res<EthtoolChannels> {
        let mut ch = EthtoolChannels { cmd: ETHTOOL_GCHANNELS, ..Default::default() };
        ethtool_ioctl(self.0, iface, &mut ch).and(Ok(ch))
    }
}

/// GetNetInfo returns information of the given network interface
pub fn get_net_info(address: &str, iface: &str) -> NetInfo {
    net_info(address, iface, || unsafe { libc::socket(libc::AF_INET, libc::SOCK_DGRAM, 0) })
}

/// GetNetInfo with the socket opener of the ioctls injected (a negative descriptor is a failure).
fn net_info(address: &str, iface: &str, open_socket: impl FnOnce() -> i32) -> NetInfo {
    let mut ni = NetInfo::default();
    ni.node_common.addr = address.to_string();
    ni.interface = iface.to_string();
    let fd = open_socket();
    if fd < 0 {
        ni.node_common.error = go_errno_text(&io::Error::last_os_error());
        return ni;
    }
    fill_net_info(&IoctlSocket(fd), iface, &mut ni);
    unsafe { libc::close(fd) };
    ni
}

fn fill_net_info(et: &dyn Ethtool, iface: &str, ni: &mut NetInfo) {
    let di = match et.drvinfo(iface) {
        Ok(di) => di,
        Err(e) => {
            ni.node_common.error = format!("Error getting driver info for {iface}: {e}");
            return;
        }
    };
    ni.driver = cstr(&di.driver);
    ni.firmware_version = cstr(&di.fw_version);
    let ring = match et.ring(iface) {
        Ok(ring) => ring,
        Err(e) => {
            ni.node_common.error = format!("Error getting ring parameters for {iface}: {e}");
            return;
        }
    };
    let mut s = NetSettings {
        rx_max_pending: ring.rx_max_pending,
        tx_max_pending: ring.tx_max_pending,
        rx_pending: ring.rx_pending,
        tx_pending: ring.tx_pending,
        ..Default::default()
    };
    let ch = et.channels(iface).unwrap_or_else(|e| {
        ni.node_common.error = format!("Error getting channels for {iface}: {e}");
        EthtoolChannels::default()
    });
    s.combined_count = ch.combined_count;
    s.max_combined = ch.max_combined;
    ni.settings = Some(s);
}

#[cfg(test)]
#[path = "collectors_tests.rs"]
mod tests;
