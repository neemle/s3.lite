//! PORT OF go-src/internal/disk/stat_linux.go (173 lines)
#![warn(unused_must_use)]
use super::*;
use crate::prelude::*;

use std::io::{BufRead, BufReader};
use std::path::Path;

// Go build tag: linux && !s390x && !arm && !386

// Where the kernel publishes the block device table and the per-device sysfs tree.
const PROC_DISKSTATS: &str = "/proc/diskstats";
const SYS_ROOT: &str = "/sys";

// GetInfo returns total and free bytes available in a directory, e.g. `/`.
#[cfg(not(any(target_arch = "s390x", target_arch = "arm", target_arch = "x86")))]
pub fn get_info(path: &str, first_time: bool) -> Result<Info> {
    get_info_from(path, first_time, Path::new(PROC_DISKSTATS), Path::new(SYS_ROOT))
}

// getInfoFrom - GetInfo with the location of the kernel tables injected.
pub(super) fn get_info_from(path: &str, first_time: bool, diskstats_path: &Path, sys_root: &Path) -> Result<Info> {
    let mut info = statfs_info(path)?;
    if first_time {
        // TODO(port): github.com/prometheus/procfs/blockdevice (NewDefaultFS / ProcDiskstats / SysBlockDeviceQueueStats) hand-rolled below
        if let Ok(diskstats) = proc_diskstats(diskstats_path) {
            fill_device_info(&mut info, &diskstats, sys_root);
        }
    }
    Ok(info)
}

// statfsInfo - capacity, inodes, fs type and device numbers of the filesystem holding `path`.
pub(super) fn statfs_info(path: &str) -> Result<Info> {
    let mut stats: libc::statfs = unsafe { std::mem::zeroed() };
    let cpath = std::ffi::CString::new(path)?;
    let result = unsafe { libc::statfs(cpath.as_ptr(), &mut stats) };
    if result != 0 {
        return Err(std::io::Error::last_os_error().into());
    }
    let mut info = info_from_statfs(&stats);

    use std::os::unix::fs::MetadataExt;
    let state = std::fs::metadata(path)?;
    let dev_id = state.dev(); // Needed to support multiple GOARCHs
    info.major = libc::major(dev_id);
    info.minor = libc::minor(dev_id);

    check_free_space(&info, path)?;
    info.used = info.total - info.free;
    Ok(info)
}

// infoFromStatfs - the Go arithmetic on unsigned 64 bit values: it wraps instead of trapping, and
// checkFreeSpace rejects the nonsense that a corrupted filesystem can produce.
#[expect(clippy::unnecessary_cast, reason = "the statfs field types differ per target")]
pub(super) fn info_from_statfs(stats: &libc::statfs) -> Info {
    let reserved_blocks = (stats.f_bfree as u64).wrapping_sub(stats.f_bavail as u64);
    Info {
        total: (stats.f_frsize as u64).wrapping_mul((stats.f_blocks as u64).wrapping_sub(reserved_blocks)),
        free: (stats.f_frsize as u64).wrapping_mul(stats.f_bavail as u64),
        files: stats.f_files as u64,
        ffree: stats.f_ffree as u64,
        fs_type: get_fs_type(stats.f_type as i64),
        ..Default::default()
    }
}

// Check for overflows.
// upstream issue 8035
// XFS can show wrong values at times error out
// in such scenarios.
pub(super) fn check_free_space(info: &Info, path: &str) -> Result<()> {
    if info.free > info.total {
        bail!("detected free space ({}) > total drive space ({}), fs corruption at ({}). please run 'fsck'", info.free, info.total, path);
    }
    Ok(())
}

// fillDeviceInfo - device name, request queue depth and rotational flag from /proc/diskstats and sysfs.
pub(super) fn fill_device_info(info: &mut Info, diskstats: &[(String, u32, u32)], sys_root: &Path) {
    let Some(dev_name) = find_device(diskstats, info.major, info.minor) else {
        return;
    };
    info.name = dev_name.clone();
    if let Ok((nr_requests, rotational)) = queue_stats_with_parent_fallback(sys_root, &dev_name) {
        info.nr_requests = nr_requests;
        let rot = rotational == 1; // Rotational is '1' if the device is HDD
        info.rotational = Some(rot);
    }
}

// findDevice - name of the device with the given numbers, ignoring all loop devices.
pub(super) fn find_device(diskstats: &[(String, u32, u32)], major: u32, minor: u32) -> Option<String> {
    diskstats
        .iter()
        .find(|(name, ma, mi)| !name.starts_with("loop") && *ma == major && *mi == minor)
        .map(|(name, _, _)| name.clone())
}

// Mostly not found error
// Check if there is a parent device:
//   e.g. if the mount is based on /dev/nvme0n1p1, let's calculate the
//        real device name (nvme0n1) to get its sysfs information
pub(super) fn queue_stats_with_parent_fallback(sys_root: &Path, dev_name: &str) -> Result<(u64, u64)> {
    let first = sys_block_device_queue_stats(sys_root, dev_name);
    if first.is_ok() {
        return first;
    }
    match std::fs::read_link(sys_root.join("class/block").join(dev_name)) {
        Ok(parent_dev_path) => {
            let parent_dev = parent_dev_path
                .parent()
                .and_then(|path| path.file_name())
                .map(|path| path.to_string_lossy().to_string())
                .unwrap_or_default();
            sys_block_device_queue_stats(sys_root, &parent_dev)
        }
        Err(_) => first,
    }
}

// helper for blockdevice.ProcDiskstats: returns (DeviceName, MajorNumber, MinorNumber)
pub(super) fn proc_diskstats(diskstats_path: &Path) -> Result<Vec<(String, u32, u32)>> {
    let f = std::fs::File::open(diskstats_path)?;
    let mut out = Vec::new();
    for line in BufReader::new(f).lines() {
        let line = line?;
        let fields: Vec<&str> = line.split_whitespace().collect();
        if fields.len() < 3 {
            continue;
        }
        let major: u32 = fields[0].parse()?;
        let minor: u32 = fields[1].parse()?;
        out.push((fields[2].to_string(), major, minor));
    }
    Ok(out)
}

// helper for blockdevice.SysBlockDeviceQueueStats: returns (NRRequests, Rotational)
pub(super) fn sys_block_device_queue_stats(sys_root: &Path, dev_name: &str) -> Result<(u64, u64)> {
    let queue = sys_root.join("block").join(dev_name).join("queue");
    let nr = std::fs::read_to_string(queue.join("nr_requests"))?;
    let rot = std::fs::read_to_string(queue.join("rotational"))?;
    Ok((nr.trim().parse()?, rot.trim().parse()?))
}

// GetDriveStats returns IO stats of the drive by its major:minor
pub fn get_drive_stats(major: u32, minor: u32) -> Result<IOStats> {
    read_drive_stats(&format!("/sys/dev/block/{}:{}/stat", major, minor))
}

pub(crate) fn read_drive_stats(stats_file: &str) -> Result<IOStats> {
    let stats = read_stat(stats_file)?;
    if stats.len() < 11 {
        bail!("found invalid format while reading {}", stats_file);
    }
    // refer https://www.kernel.org/doc/Documentation/block/stat.txt
    let mut iostats = IOStats {
        read_i_os: stats[0],
        read_merges: stats[1],
        read_sectors: stats[2],
        read_ticks: stats[3],
        write_i_os: stats[4],
        write_merges: stats[5],
        write_sectors: stats[6],
        write_ticks: stats[7],
        current_i_os: stats[8],
        total_ticks: stats[9],
        req_ticks: stats[10],
        ..Default::default()
    };
    // as per the doc, only 11 fields are guaranteed
    // only set if available
    if stats.len() > 14 {
        iostats.discard_i_os = stats[11];
        iostats.discard_merges = stats[12];
        iostats.discard_sectors = stats[13];
        iostats.discard_ticks = stats[14];
    }
    Ok(iostats)
}

pub(crate) fn read_stat(file_name: &str) -> Result<Vec<u64>> {
    let file = std::fs::File::open(file_name)?;

    let mut buffer = String::new();
    BufReader::new(file).read_line(&mut buffer)?;
    let stat_line = buffer.trim();
    let mut stats: Vec<u64> = Vec::new();
    for token in stat_line.split_whitespace() {
        let ui64: u64 = token.parse()?;
        stats.push(ui64);
    }

    Ok(stats)
}
