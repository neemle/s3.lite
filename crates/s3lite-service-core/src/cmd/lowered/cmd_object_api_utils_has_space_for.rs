//! Items lowered out of `cmd/object_api_utils/part_05_has_space_for` so that the crates form a DAG (services split, phase A).



use crate::cmd::HostPorts;
use s3lite_kernel::domain::kernel::global_context::GLOBAL_CONTEXT;
use crate::cmd::DISK_ASSUME_UNKNOWN_SIZE;
use crate::cmd::DISK_FILL_FRACTION;
use crate::cmd::DISK_MIN_INODES;
use s3lite_types::cmd::DiskInfo;
use anyhow::Result;
use crate::cmd::peers_log_if;
/// The drive when it is online and has a capacity (offline, no inodes or something else is wrong otherwise).
pub fn usable_disk(disk: &Option<DiskInfo>) -> Option<&DiskInfo> {
    disk.as_ref().filter(|disk| disk.total != 0)
}

/// Logs why each drive that cannot take data cannot.
pub fn log_unusable_disks(disks: &[Option<DiskInfo>]) {
    let reasons: Vec<String> = disks
        .iter()
        .enumerate()
        .filter_map(|(index, disk)| match disk {
            None => Some(format!("disk[{index}]: offline")),
            Some(disk) if !disk.error.is_empty() => Some(format!("disk {}: {}", disk.endpoint, disk.error)),
            Some(disk) if disk.total == 0 => Some(format!("disk {}: total is zero", disk.endpoint)),
            Some(_) => None,
        })
        .collect();
    // Log disk errors.
    // errors.Join(errs...)
    let joined = (!reasons.is_empty()).then(|| anyhow::anyhow!(reasons.join("\n")));
    peers_log_if(&GLOBAL_CONTEXT, joined, &[]);
}

/// Whether every drive has `per_disk` bytes free, ignoring diskFillFraction (and enough inodes where they are counted).
pub fn each_disk_fits(runtime: HostPorts<'_>, usable: &[&DiskInfo], per_disk: i64) -> bool {
    let counts_inodes = !runtime.node.is_erasure_sd();
    usable.iter().all(|disk| {
        // We have an inode count, but not enough inodes.
        let short_of_inodes = counts_inodes && disk.free_inodes < DISK_MIN_INODES as u64 && disk.used_inodes > 0;
        !short_of_inodes && disk.free as i64 > per_disk
    })
}

// hasSpaceFor returns whether the disks have space for and object of a given size.
pub fn has_space_for(runtime: HostPorts<'_>, disks: &[Option<DiskInfo>], size: i64) -> Result<bool> {
    // We multiply the size by 2 to account for erasure coding.
    // If no size, assume diskAssumeUnknownSize.
    let size = if size * 2 < 0 { DISK_ASSUME_UNKNOWN_SIZE } else { size * 2 };

    let usable: Vec<&DiskInfo> = disks.iter().filter_map(usable_disk).collect();
    if usable.len() < disks.len() / 2 || usable.is_empty() {
        log_unusable_disks(disks);
        return Err(anyhow::anyhow!(
            "not enough online disks to calculate the available space, need {}, found {}",
            (disks.len() / 2) + 1,
            usable.len()
        ));
    }

    // Check we have enough on each disk, ignoring diskFillFraction.
    if !each_disk_fits(runtime, &usable, size / usable.len() as i64) {
        return Ok(false);
    }

    // Make sure we can fit "size" on to the disk without getting above the diskFillFraction
    let available: u64 = usable.iter().map(|disk| disk.total - disk.used).sum();
    // A shortfall leaves nothing for the required free-space reserve.
    let left = available.saturating_sub(size as u64);

    // wantLeft is how much space there at least must be left.
    let total: u64 = usable.iter().map(|disk| disk.total).sum();
    let want_left = ((total as f64) * (1.0 - DISK_FILL_FRACTION)) as u64;
    Ok(left > want_left)
}

#[cfg(test)]
#[path = "cmd_object_api_utils_has_space_for_tests.rs"]
mod cmd_object_api_utils_has_space_for_tests;
