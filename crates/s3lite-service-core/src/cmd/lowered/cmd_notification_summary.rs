//! Items lowered out of `cmd/notification_summary` so that the crates form a DAG (services split, phase A).

use s3lite_types::cmd::StorageInfo;
use s3lite_admin_types as admin_types;

/// GetTotalUsableCapacity gets the total usable capacity in the cluster.
pub fn get_total_usable_capacity(disk_info: &[admin_types::Disk], storage_info: &StorageInfo) -> u64 {
    let mut capacity: u64 = 0;
    for disk in disk_info {
        // Ignore invalid.
        if disk.pool_index < 0 || storage_info.backend.standard_sc_data.len() <= disk.pool_index as usize {
            // upstream issue 16500
            continue;
        }
        // Ignore parity disks
        if disk.disk_index < storage_info.backend.standard_sc_data[disk.pool_index as usize] as _ {
            capacity += disk.total_space;
        }
    }
    capacity
}

/// GetTotalUsableCapacityFree gets the total usable capacity free in the cluster.
pub fn get_total_usable_capacity_free(disk_info: &[admin_types::Disk], storage_info: &StorageInfo) -> u64 {
    let mut capacity: u64 = 0;
    for disk in disk_info {
        // Ignore invalid.
        if disk.pool_index < 0 || storage_info.backend.standard_sc_data.len() <= disk.pool_index as usize {
            // upstream issue 16500
            continue;
        }
        // Ignore parity disks
        if disk.disk_index < storage_info.backend.standard_sc_data[disk.pool_index as usize] as _ {
            capacity += disk.available_space;
        }
    }
    capacity
}

#[cfg(test)]
#[path = "cmd_notification_summary_tests.rs"]
mod cmd_notification_summary_tests;
