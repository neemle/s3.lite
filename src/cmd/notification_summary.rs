//! PORT OF go-src/cmd/notification-summary.go (70 lines)
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use super::*;
use crate::prelude::*;

use crate::madmin;

/// GetTotalCapacity gets the total capacity in the cluster.
pub fn GetTotalCapacity(diskInfo: &[madmin::Disk]) -> u64 {
    let mut capacity: u64 = 0;
    for disk in diskInfo {
        capacity += disk.TotalSpace;
    }
    capacity
}

/// GetTotalUsableCapacity gets the total usable capacity in the cluster.
pub fn GetTotalUsableCapacity(diskInfo: &[madmin::Disk], s: &StorageInfo) -> u64 {
    let mut capacity: u64 = 0;
    for disk in diskInfo {
        // Ignore invalid.
        if disk.PoolIndex < 0 || s.Backend.StandardSCData.len() <= disk.PoolIndex as usize {
            // https://github.com/minio/minio/issues/16500
            continue;
        }
        // Ignore parity disks
        if disk.DiskIndex < s.Backend.StandardSCData[disk.PoolIndex as usize] as _ {
            capacity += disk.TotalSpace;
        }
    }
    capacity
}

/// GetTotalCapacityFree gets the total capacity free in the cluster.
pub fn GetTotalCapacityFree(diskInfo: &[madmin::Disk]) -> u64 {
    let mut capacity: u64 = 0;
    for d in diskInfo {
        capacity += d.AvailableSpace;
    }
    capacity
}

/// GetTotalUsableCapacityFree gets the total usable capacity free in the cluster.
pub fn GetTotalUsableCapacityFree(diskInfo: &[madmin::Disk], s: &StorageInfo) -> u64 {
    let mut capacity: u64 = 0;
    for disk in diskInfo {
        // Ignore invalid.
        if disk.PoolIndex < 0 || s.Backend.StandardSCData.len() <= disk.PoolIndex as usize {
            // https://github.com/minio/minio/issues/16500
            continue;
        }
        // Ignore parity disks
        if disk.DiskIndex < s.Backend.StandardSCData[disk.PoolIndex as usize] as _ {
            capacity += disk.AvailableSpace;
        }
    }
    capacity
}
