use std::path::Path;
use std::io;
use crate::info::collectors::read_text;
use crate::info::collectors::read_trim;

use crate::info::collectors::{Res, SYS_ERR_AUDIT_ENABLED, SYS_ERR_UPDATEDB_INSTALLED, wire_errno_text};
use crate::info::impl_timed_action_nodecommon::SysErrors;
use crate::info::sys_config::{Partition, Partitions};
use super::sysroot::sys_path;
/// Whether a process named `kauditd` runs (an unreadable /proc has no processes to find, the caller has read
/// /proc/cmdline already).
fn kauditd_running() -> bool {
    std::fs::read_dir(sys_path("/proc")).into_iter().flatten().flatten().any(|element| {
        let name = element.file_name().to_string_lossy().to_string();
        name.bytes().all(|byte| byte.is_ascii_digit()) && read_trim(&format!("/proc/{name}/comm")).as_deref() == Some("kauditd")
    })
}

/// Audit is enabled if either `audit=1` is present in /proc/cmdline or the `kauditd` process is running
pub(crate) fn audit_enabled() -> Res<bool> {
    if read_text("/proc/cmdline")?.contains("audit=1") {
        return Ok(true);
    }
    Ok(kauditd_running())
}

/// Whether `bin` is a file in one of the `:` separated directories.
pub(crate) fn in_dirs(dirs: &str, bin: &str) -> bool {
    dirs.split(':').any(|directory| Path::new(directory).join(bin).is_file())
}

/// GetSysErrors returns issues in system setup/config
pub async fn get_sys_errors<C: ?Sized>(_ctx: &C, address: &str) -> SysErrors {
    sys_errors(address, &std::env::var("PATH").unwrap_or_default())
}

/// The system errors of a node whose executables are looked up in the `:` separated `path_dirs`.
pub(crate) fn sys_errors(address: &str, path_dirs: &str) -> SysErrors {
    let mut se = SysErrors::default();
    se.node_common.addr = address.to_string();
    match audit_enabled() {
        Err(error) => se.node_common.error = format!("audit: {error}"),
        Ok(true) => se.errors.push(SYS_ERR_AUDIT_ENABLED.to_string()),
        Ok(false) => {}
    }
    if in_dirs(path_dirs, "updatedb") {
        se.errors.push(SYS_ERR_UPDATEDB_INSTALLED.to_string());
    }
    se
}

// ---- partitions (gopsutil disk.Partitions / disk.Usage + udev drive info) -----------------------------------------

use super::fs_types::FS_TYPE_MAP;

pub(crate) fn fs_type_name(f_type: i64) -> String {
    FS_TYPE_MAP.iter().find(|(magic, _)| *magic == f_type).map(|(_, n)| n.to_string()).unwrap_or_default()
}

pub(crate) fn unescape_fstab(text: &str) -> String {
    text.replace("\\040", " ").replace("\\011", "\t").replace("\\012", "\n").replace("\\134", "\\")
}

pub(crate) struct MountEntry {
    pub(crate) device: String,
    pub(crate) mountpoint: String,
    pub(crate) fstype: String,
    pub(crate) opts: Vec<String>,
}

/// One line of /proc/1/mountinfo, the way gopsutil reads it.
pub(crate) fn parse_mountinfo(line: &str) -> Option<MountEntry> {
    let (left, right) = line.split_once(" - ")?;
    let left_fields: Vec<&str> = left.split_whitespace().collect();
    let right_fields: Vec<&str> = right.split_whitespace().collect();
    if left_fields.len() < 6 || right_fields.len() < 2 {
        return None;
    }
    let mut options: Vec<String> = left_fields[5].split(',').map(std::string::ToString::to_string).collect();
    if left_fields[3] != "/" {
        options.push("bind".to_string());
    }
    Some(MountEntry { device: right_fields[1].to_string(), mountpoint: unescape_fstab(left_fields[4]), fstype: right_fields[0].to_string(), opts: options })
}

fn read_mounts() -> Res<Vec<MountEntry>> {
    let text = read_text("/proc/1/mountinfo").or_else(|_| read_text("/proc/self/mountinfo"))?;
    Ok(text.lines().filter_map(parse_mountinfo).collect())
}

/// Entries of /proc/filesystems without `nodev`: the physical file systems.
fn physical_filesystems() -> Res<Vec<String>> {
    let text = read_text("/proc/filesystems")?;
    Ok(text.lines().filter(|line| !line.starts_with("nodev")).map(|line| line.trim().to_string()).collect())
}

pub(crate) struct DiskUsage {
    fstype: String,
    total: u64,
    free: u64,
    inodes_total: u64,
    inodes_free: u64,
}

pub(crate) fn disk_usage(path: &str) -> Res<DiskUsage> {
    let c_path = std::ffi::CString::new(path).map_err(|error| error.to_string())?;
    let mut state: libc::statfs = unsafe { std::mem::zeroed() };
    if unsafe { libc::statfs(c_path.as_ptr(), &mut state) } != 0 {
        return Err(wire_errno_text(&io::Error::last_os_error()));
    }
    let bs = state.f_bsize as u64;
    Ok(DiskUsage {
        fstype: fs_type_name(state.f_type as i64),
        total: state.f_blocks as u64 * bs,
        free: state.f_bavail as u64 * bs,
        inodes_total: state.f_files as u64,
        inodes_free: state.f_ffree as u64,
    })
}

pub(crate) struct DriveHw {
    pub(crate) model: String,
    pub(crate) revision: String,
    pub(crate) major: u32,
    pub(crate) minor: u32,
}

/// getDriveHwInfo: major:minor from /sys/class/block, model / revision from the udev database.
pub(crate) fn drive_hw_info(device: &str) -> DriveHw {
    let mut hw = DriveHw { model: String::new(), revision: String::new(), major: 0, minor: 0 };
    let name = device.replace("/dev/", "");
    let Some(mm) = read_trim(&format!("/sys/class/block/{name}/dev")) else { return hw };
    let (maj, min) = mm.split_once(':').unwrap_or((&mm, ""));
    hw.major = maj.parse().unwrap_or(0);
    hw.minor = min.parse().unwrap_or(0);
    let data = std::fs::read_to_string(sys_path(&format!("/run/udev/data/b{mm}"))).unwrap_or_default();
    for line in data.lines() {
        match line.split_once('=') {
            Some(("E:ID_MODEL", value)) => hw.model = value.to_string(),
            Some(("E:ID_REVISION", value)) => hw.revision = value.to_string(),
            _ => {}
        }
        if !hw.model.is_empty() && !hw.revision.is_empty() {
            break;
        }
    }
    hw
}

fn partition_of(mount: &MountEntry) -> Partition {
    let usage = match disk_usage(&mount.mountpoint) {
        Ok(usage) => usage,
        Err(error) => return Partition { device: mount.device.clone(), error: error, ..Default::default() },
    };
    let hw = if mount.device.starts_with("/dev/") && !mount.device.starts_with("/dev/loop") {
        drive_hw_info(&mount.device)
    } else {
        DriveHw { model: String::new(), revision: String::new(), major: 0, minor: 0 }
    };
    Partition {
        device: mount.device.clone(),
        major: hw.major,
        minor: hw.minor,
        model: hw.model,
        revision: hw.revision,
        mountpoint: mount.mountpoint.clone(),
        fs_type: mount.fstype.clone(),
        mount_options: mount.opts.join(","),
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
    let mut partitions = Partitions::default();
    partitions.node_common.addr = address.to_string();
    let parts = read_mounts().and_then(|mounts| physical_filesystems().map(|fs| (mounts, fs)));
    match parts {
        Err(error) => partitions.node_common.error = error,
        Ok((mounts, fs)) => {
            for mount in mounts.iter().filter(|mount| mount.device != "none" && fs.contains(&mount.fstype)) {
                partitions.partitions.push(partition_of(mount));
            }
        }
    }
    partitions
}

// ---- network interface (safchain/ethtool) ---------------------------------------------------------------------------

const SIOCETHTOOL: libc::c_ulong = 0x8946;
pub(crate) const ETHTOOL_GDRVINFO: u32 = 0x03;
pub(crate) const ETHTOOL_GRINGPARAM: u32 = 0x10;
pub(crate) const ETHTOOL_GCHANNELS: u32 = 0x3c;

#[repr(C)]
pub(crate) struct EthtoolDrvinfo {
    pub(crate) cmd: u32,
    pub(crate) driver: [u8; 32],
    version: [u8; 32],
    pub(crate) fw_version: [u8; 32],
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
pub(crate) struct EthtoolRing {
    pub(crate) cmd: u32,
    pub(crate) rx_max_pending: u32,
    pub(crate) rx_mini_max_pending: u32,
    pub(crate) rx_jumbo_max_pending: u32,
    pub(crate) tx_max_pending: u32,
    pub(crate) rx_pending: u32,
    pub(crate) rx_mini_pending: u32,
    pub(crate) rx_jumbo_pending: u32,
    pub(crate) tx_pending: u32,
}

#[repr(C)]
#[derive(Default)]
pub(crate) struct EthtoolChannels {
    pub(crate) cmd: u32,
    pub(crate) max_rx: u32,
    pub(crate) max_tx: u32,
    pub(crate) max_other: u32,
    pub(crate) max_combined: u32,
    pub(crate) rx_count: u32,
    pub(crate) tx_count: u32,
    pub(crate) other_count: u32,
    pub(crate) combined_count: u32,
}

#[repr(C)]
pub(super) struct Ifreq {
    name: [u8; 16],
    data: *mut libc::c_void,
    pad: [u8; 16],
}

pub(super) fn syscall_result(result: i32, last_error: fn() -> io::Error) -> io::Result<i32> {
    if result < 0 {
        return Err(last_error());
    }
    Ok(result)
}

pub(super) fn raw_ethtool_ioctl(fd: i32, request: &mut Ifreq) -> io::Result<()> {
    syscall_result(unsafe { libc::ioctl(fd, SIOCETHTOOL, request as *mut Ifreq) }, io::Error::last_os_error).map(|_| ())
}

pub(crate) fn cstr(bytes: &[u8]) -> String {
    let end = bytes.iter().position(|byte| *byte == 0).unwrap_or(bytes.len());
    String::from_utf8_lossy(&bytes[..end]).to_string()
}

/// The three ethtool queries of the collector: ioctls on a socket in production, canned answers in the tests.
pub(crate) trait Ethtool {
    fn drvinfo(&self, iface: &str) -> Res<EthtoolDrvinfo>;
    fn ring(&self, iface: &str) -> Res<EthtoolRing>;
    fn channels(&self, iface: &str) -> Res<EthtoolChannels>;
}

/// An AF_INET datagram socket the ethtool ioctls are issued on.
pub(crate) struct IoctlSocket {
    fd: i32,
    invoke: EthtoolIoctl,
}

pub(super) type EthtoolIoctl = fn(i32, &mut Ifreq) -> io::Result<()>;

impl IoctlSocket {
    pub(super) fn new(fd: i32, invoke: EthtoolIoctl) -> Self {
        Self { fd, invoke }
    }

    pub(super) fn ethtool_ioctl<T>(&self, iface: &str, request: &mut T) -> Res<()> {
        let mut ifr = Ifreq { name: [0; 16], data: std::ptr::from_mut(request).cast(), pad: [0; 16] };
        if iface.len() >= ifr.name.len() {
            return Err("name too long".to_string());
        }
        ifr.name[..iface.len()].copy_from_slice(iface.as_bytes());
        (self.invoke)(self.fd, &mut ifr).map_err(|error| wire_errno_text(&error))
    }
}

#[cfg(test)]
#[path = "ethtool_ioctl_tests.rs"]
mod ethtool_ioctl_tests;
