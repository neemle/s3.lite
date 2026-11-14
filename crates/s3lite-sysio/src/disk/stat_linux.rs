//! PORT OF go-src/internal/disk/stat_linux.go (173 lines)
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use super::*;
use crate::prelude::*;

use std::io::{BufRead, BufReader};
use std::path::Path;

// Go build tag: linux && !s390x && !arm && !386

// Where the kernel publishes the block device table and the per-device sysfs tree.
const PROC_DISKSTATS: &str = "/proc/diskstats";
const SYS_ROOT: &str = "/sys";

// GetInfo returns total and free bytes available in a directory, e.g. `/`.
#[cfg(all(target_os = "linux", not(any(target_arch = "s390x", target_arch = "arm", target_arch = "x86"))))]
pub fn GetInfo(path: &str, firstTime: bool) -> Result<Info> {
    getInfoFrom(path, firstTime, Path::new(PROC_DISKSTATS), Path::new(SYS_ROOT))
}

// getInfoFrom - GetInfo with the location of the kernel tables injected.
pub(super) fn getInfoFrom(path: &str, firstTime: bool, diskstatsPath: &Path, sysRoot: &Path) -> Result<Info> {
    let mut info = statfsInfo(path)?;
    if firstTime {
        // TODO(port): github.com/prometheus/procfs/blockdevice (NewDefaultFS / ProcDiskstats / SysBlockDeviceQueueStats) hand-rolled below
        if let Ok(diskstats) = procDiskstats(diskstatsPath) {
            fillDeviceInfo(&mut info, &diskstats, sysRoot);
        }
    }
    Ok(info)
}

// statfsInfo - capacity, inodes, fs type and device numbers of the filesystem holding `path`.
pub(super) fn statfsInfo(path: &str) -> Result<Info> {
    let mut s: libc::statfs = unsafe { std::mem::zeroed() };
    let cpath = std::ffi::CString::new(path)?;
    let r = unsafe { libc::statfs(cpath.as_ptr(), &mut s) };
    if r != 0 {
        return Err(std::io::Error::last_os_error().into());
    }
    let mut info = infoFromStatfs(&s);

    use std::os::unix::fs::MetadataExt;
    let st = std::fs::metadata(path)?;
    let devID = st.dev(); // Needed to support multiple GOARCHs
    info.Major = unsafe { libc::major(devID) };
    info.Minor = unsafe { libc::minor(devID) };

    checkFreeSpace(&info, path)?;
    info.Used = info.Total - info.Free;
    Ok(info)
}

// infoFromStatfs - the Go arithmetic on unsigned 64 bit values: it wraps instead of trapping, and
// checkFreeSpace rejects the nonsense that a corrupted filesystem can produce.
#[allow(clippy::unnecessary_cast)] // the statfs field types differ per target
pub(super) fn infoFromStatfs(s: &libc::statfs) -> Info {
    let reservedBlocks = (s.f_bfree as u64).wrapping_sub(s.f_bavail as u64);
    Info {
        Total: (s.f_frsize as u64).wrapping_mul((s.f_blocks as u64).wrapping_sub(reservedBlocks)),
        Free: (s.f_frsize as u64).wrapping_mul(s.f_bavail as u64),
        Files: s.f_files as u64,
        Ffree: s.f_ffree as u64,
        FSType: getFSType(s.f_type as i64),
        ..Default::default()
    }
}

// Check for overflows.
// upstream issue 8035
// XFS can show wrong values at times error out
// in such scenarios.
pub(super) fn checkFreeSpace(info: &Info, path: &str) -> Result<()> {
    if info.Free > info.Total {
        bail!("detected free space ({}) > total drive space ({}), fs corruption at ({}). please run 'fsck'", info.Free, info.Total, path);
    }
    Ok(())
}

// fillDeviceInfo - device name, request queue depth and rotational flag from /proc/diskstats and sysfs.
pub(super) fn fillDeviceInfo(info: &mut Info, diskstats: &[(String, u32, u32)], sysRoot: &Path) {
    let devName = match findDevice(diskstats, info.Major, info.Minor) {
        Some(n) => n,
        None => return,
    };
    info.Name = devName.clone();
    if let Ok((nrRequests, rotational)) = queueStatsWithParentFallback(sysRoot, &devName) {
        info.NRRequests = nrRequests;
        let rot = rotational == 1; // Rotational is '1' if the device is HDD
        info.Rotational = Some(rot);
    }
}

// findDevice - name of the device with the given numbers, ignoring all loop devices.
pub(super) fn findDevice(diskstats: &[(String, u32, u32)], major: u32, minor: u32) -> Option<String> {
    diskstats
        .iter()
        .find(|(name, ma, mi)| !name.starts_with("loop") && *ma == major && *mi == minor)
        .map(|(name, _, _)| name.clone())
}

// Mostly not found error
// Check if there is a parent device:
//   e.g. if the mount is based on /dev/nvme0n1p1, let's calculate the
//        real device name (nvme0n1) to get its sysfs information
pub(super) fn queueStatsWithParentFallback(sysRoot: &Path, devName: &str) -> Result<(u64, u64)> {
    let first = sysBlockDeviceQueueStats(sysRoot, devName);
    if first.is_ok() {
        return first;
    }
    match std::fs::read_link(sysRoot.join("class/block").join(devName)) {
        Ok(parentDevPath) => {
            let parentDev = parentDevPath
                .parent()
                .and_then(|p| p.file_name())
                .map(|p| p.to_string_lossy().to_string())
                .unwrap_or_default();
            sysBlockDeviceQueueStats(sysRoot, &parentDev)
        }
        Err(_) => first,
    }
}

// helper for blockdevice.ProcDiskstats: returns (DeviceName, MajorNumber, MinorNumber)
pub(super) fn procDiskstats(diskstatsPath: &Path) -> Result<Vec<(String, u32, u32)>> {
    let f = std::fs::File::open(diskstatsPath)?;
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
pub(super) fn sysBlockDeviceQueueStats(sysRoot: &Path, devName: &str) -> Result<(u64, u64)> {
    let queue = sysRoot.join("block").join(devName).join("queue");
    let nr = std::fs::read_to_string(queue.join("nr_requests"))?;
    let rot = std::fs::read_to_string(queue.join("rotational"))?;
    Ok((nr.trim().parse()?, rot.trim().parse()?))
}

// GetDriveStats returns IO stats of the drive by its major:minor
pub fn GetDriveStats(major: u32, minor: u32) -> Result<IOStats> {
    readDriveStats(&format!("/sys/dev/block/{}:{}/stat", major, minor))
}

pub fn readDriveStats(statsFile: &str) -> Result<IOStats> {
    let stats = readStat(statsFile)?;
    if stats.len() < 11 {
        bail!("found invalid format while reading {}", statsFile);
    }
    // refer https://www.kernel.org/doc/Documentation/block/stat.txt
    let mut iostats = IOStats {
        ReadIOs: stats[0],
        ReadMerges: stats[1],
        ReadSectors: stats[2],
        ReadTicks: stats[3],
        WriteIOs: stats[4],
        WriteMerges: stats[5],
        WriteSectors: stats[6],
        WriteTicks: stats[7],
        CurrentIOs: stats[8],
        TotalTicks: stats[9],
        ReqTicks: stats[10],
        ..Default::default()
    };
    // as per the doc, only 11 fields are guaranteed
    // only set if available
    if stats.len() > 14 {
        iostats.DiscardIOs = stats[11];
        iostats.DiscardMerges = stats[12];
        iostats.DiscardSectors = stats[13];
        iostats.DiscardTicks = stats[14];
    }
    Ok(iostats)
}

pub fn readStat(fileName: &str) -> Result<Vec<u64>> {
    let file = std::fs::File::open(fileName)?;

    let mut s = String::new();
    BufReader::new(file).read_line(&mut s)?;
    let statLine = s.trim();
    let mut stats: Vec<u64> = Vec::new();
    for token in statLine.split_whitespace() {
        let ui64: u64 = token.parse()?;
        stats.push(ui64);
    }

    Ok(stats)
}
