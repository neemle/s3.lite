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
use crate::info::parse_read::{go_errno_text, go_io_err, read_text, read_trim};
use crate::info::info_time::fill_net_info;
use crate::info::constants::{FS_TYPE_MAP, SIOCETHTOOL, SRV_NOT_INSTALLED, SRV_SE_LINUX, SYS_ERR_AUDIT_ENABLED, SYS_ERR_UPDATEDB_INSTALLED};
use crate::info::usage::Usage;
use crate::info::sys_errors::SysErrors;
use crate::info::sys_service::SysService;
use crate::info::sys_services::SysServices;
use crate::info::partition::Partition;
use crate::info::partitions::Partitions;
use crate::info::net_info::NetInfo;
use crate::info::res::Res;
use crate::info::mount_entry::MountEntry;
use crate::info::drive_hw::DriveHw;
use crate::info::ifreq::Ifreq;
use crate::info::ioctl_socket::IoctlSocket;

fn selinux_service() -> Res<SysService> {
    let mut ss = SysService { name: SRV_SE_LINUX.to_string(), ..Default::default() };
    let text = match std::fs::read_to_string(sys_path("/etc/selinux/config")) {
        Ok(text) => text,
        Err(error) if error.kind() == io::ErrorKind::NotFound => {
            ss.status = SRV_NOT_INSTALLED.to_string();
            return Ok(ss);
        }
        Err(error) => return Err(go_io_err("open", "/etc/selinux/config", &error)),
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

/// Whether a process named `kauditd` runs (an unreadable /proc has no processes to find, the caller has read
/// /proc/cmdline already).
fn kauditd_running() -> bool {
    std::fs::read_dir(sys_path("/proc")).into_iter().flatten().flatten().any(|element| {
        let name = element.file_name().to_string_lossy().to_string();
        name.bytes().all(|byte| byte.is_ascii_digit()) && read_trim(&format!("/proc/{name}/comm")).as_deref() == Some("kauditd")
    })
}

/// Audit is enabled if either `audit=1` is present in /proc/cmdline or the `kauditd` process is running
pub(super) fn audit_enabled() -> Res<bool> {
    if read_text("/proc/cmdline")?.contains("audit=1") {
        return Ok(true);
    }
    Ok(kauditd_running())
}

/// Whether `bin` is a file in one of the `:` separated directories.
pub(super) fn in_dirs(dirs: &str, bin: &str) -> bool {
    dirs.split(':').any(|directory| Path::new(directory).join(bin).is_file())
}

/// GetSysErrors returns issues in system setup/config
pub async fn get_sys_errors<C: ?Sized>(_ctx: &C, address: &str) -> SysErrors {
    sys_errors(address, &std::env::var("PATH").unwrap_or_default())
}

/// The system errors of a node whose executables are looked up in the `:` separated `path_dirs`.
pub(super) fn sys_errors(address: &str, path_dirs: &str) -> SysErrors {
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

pub(super) fn fs_type_name(f_type: i64) -> String {
    FS_TYPE_MAP.iter().find(|(magic, _)| *magic == f_type).map(|(_, n)| n.to_string()).unwrap_or_default()
}

pub(super) fn unescape_fstab(text: &str) -> String {
    text.replace("\\040", " ").replace("\\011", "\t").replace("\\012", "\n").replace("\\134", "\\")
}

/// One line of /proc/1/mountinfo, the way gopsutil reads it.
pub(super) fn parse_mountinfo(line: &str) -> Option<MountEntry> {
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

pub(super) fn disk_usage(path: &str) -> Res<Usage> {
    let c_path = std::ffi::CString::new(path).map_err(|error| error.to_string())?;
    let mut state: libc::statfs = unsafe { std::mem::zeroed() };
    if unsafe { libc::statfs(c_path.as_ptr(), &mut state) } != 0 {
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

/// getDriveHwInfo: major:minor from /sys/class/block, model / revision from the udev database.
pub(super) fn drive_hw_info(device: &str) -> DriveHw {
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

pub(super) fn ethtool_ioctl<T>(fd: i32, iface: &str, request: &mut T) -> Res<()> {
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

pub(crate) fn cstr(bytes: &[u8]) -> String {
    let end = bytes.iter().position(|byte| *byte == 0).unwrap_or(bytes.len());
    String::from_utf8_lossy(&bytes[..end]).to_string()
}

/// GetNetInfo returns information of the given network interface
pub fn get_net_info(address: &str, iface: &str) -> NetInfo {
    net_info(address, iface, &mut || unsafe { libc::socket(libc::AF_INET, libc::SOCK_DGRAM, 0) })
}

/// GetNetInfo with the socket opener of the ioctls injected (a negative descriptor is a failure).
pub(super) fn net_info(address: &str, iface: &str, open_socket: &mut dyn FnMut() -> i32) -> NetInfo {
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
