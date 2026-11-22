//! PORT OF go-src/cmd/notification-summary.go (70 lines)
#![warn(unused_must_use)]

use super::*;
use s3lite_admin_types as admin_types;

/// GetTotalCapacity gets the total capacity in the cluster.
pub fn get_total_capacity(disk_info: &[admin_types::Disk]) -> u64 {
    let mut capacity: u64 = 0;
    for disk in disk_info {
        capacity += disk.total_space;
    }
    capacity
}


/// GetTotalCapacityFree gets the total capacity free in the cluster.
pub fn get_total_capacity_free(disk_info: &[admin_types::Disk]) -> u64 {
    let mut capacity: u64 = 0;
    for disk in disk_info {
        capacity += disk.available_space;
    }
    capacity
}

