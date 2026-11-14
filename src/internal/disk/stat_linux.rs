//! PORT OF go-src/internal/disk/stat_linux.go (173 lines)
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use super::*;
use crate::prelude::*;

use std::io::{BufRead, BufReader};

// Go build tag: linux && !s390x && !arm && !386

// GetInfo returns total and free bytes available in a directory, e.g. `/`.
#[cfg(all(target_os = "linux", not(any(target_arch = "s390x", target_arch = "arm", target_arch = "x86"))))]
pub fn GetInfo(path: &str, firstTime: bool) -> Result<Info> {
    let mut s: libc::statfs = unsafe { std::mem::zeroed() };
    let cpath = std::ffi::CString::new(path)?;
    let r = unsafe { libc::statfs(cpath.as_ptr(), &mut s) };
    if r != 0 {
        return Err(std::io::Error::last_os_error().into());
    }
    let reservedBlocks = (s.f_bfree - s.f_bavail) as u64;
    let mut info = Info {
        Total: (s.f_frsize as u64) * (s.f_blocks as u64 - reservedBlocks),
        Free: (s.f_frsize as u64) * (s.f_bavail as u64),
        Files: s.f_files as u64,
        Ffree: s.f_ffree as u64,
        FSType: getFSType(s.f_type as i64),
        ..Default::default()
    };

    use std::os::unix::fs::MetadataExt;
    let st = std::fs::metadata(path)?;
    let devID = st.dev(); // Needed to support multiple GOARCHs
    info.Major = unsafe { libc::major(devID) };
    info.Minor = unsafe { libc::minor(devID) };

    // Check for overflows.
    // https://github.com/minio/minio/issues/8035
    // XFS can show wrong values at times error out
    // in such scenarios.
    if info.Free > info.Total {
        bail!("detected free space ({}) > total drive space ({}), fs corruption at ({}). please run 'fsck'", info.Free, info.Total, path);
    }
    info.Used = info.Total - info.Free;

    if firstTime {
        // TODO(port): github.com/prometheus/procfs/blockdevice (NewDefaultFS / ProcDiskstats / SysBlockDeviceQueueStats) hand-rolled below
        if let Ok(diskstats) = procDiskstats() {
            let mut devName = String::new();
            for (name, major, minor) in diskstats {
                // ignore all loop devices
                if name.starts_with("loop") {
                    continue;
                }
                if major == info.Major && minor == info.Minor {
                    devName = name;
                    break;
                }
            }
            if devName != "" {
                info.Name = devName.clone();
                let mut qst = sysBlockDeviceQueueStats(&devName);
                if qst.is_err() {
                    // Mostly not found error
                    // Check if there is a parent device:
                    //   e.g. if the mount is based on /dev/nvme0n1p1, let's calculate the
                    //        real device name (nvme0n1) to get its sysfs information
                    let parentDevPath = std::fs::read_link(format!("/sys/class/block/{}", devName));
                    if let Ok(parentDevPath) = parentDevPath {
                        let parentDev = parentDevPath
                            .parent()
                            .and_then(|p| p.file_name())
                            .map(|p| p.to_string_lossy().to_string())
                            .unwrap_or_default();
                        qst = sysBlockDeviceQueueStats(&parentDev);
                    }
                }
                if let Ok((nrRequests, rotational)) = qst {
                    info.NRRequests = nrRequests;
                    let rot = rotational == 1; // Rotational is '1' if the device is HDD
                    info.Rotational = Some(rot);
                }
            }
        }
    }

    Ok(info)
}

// helper for blockdevice.ProcDiskstats: returns (DeviceName, MajorNumber, MinorNumber)
fn procDiskstats() -> Result<Vec<(String, u32, u32)>> {
    let f = std::fs::File::open("/proc/diskstats")?;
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
fn sysBlockDeviceQueueStats(devName: &str) -> Result<(u64, u64)> {
    let nr = std::fs::read_to_string(format!("/sys/block/{}/queue/nr_requests", devName))?;
    let rot = std::fs::read_to_string(format!("/sys/block/{}/queue/rotational", devName))?;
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
