use s3lite_time::Timestamp;
use anyhow::anyhow;
use crate::prelude::Result;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use crate::info::Disk;
use crate::heal::heal_drive_info::HealDriveInfo;
use crate::heal::set_status::SetStatus;

pub(crate) fn is_zero_usize(value: &usize) -> bool {
    *value == 0
}

pub(super) fn count_state(drives: &[HealDriveInfo], state: &str) -> i32 {
    drives.iter().filter(|drive| drive.state == state).count() as i32
}

// pushMissing appends the items of `from` that `into` does not have yet.
pub(super) fn push_missing(into: &mut Vec<String>, from: &[String]) {
    for item in from {
        if !into.contains(item) {
            into.push(item.clone());
        }
    }
}

// mergeSet adds the status of a set, or folds it into the status of the same set that is already there.
pub(super) fn merge_set(sets: &mut Vec<SetStatus>, set: &SetStatus) {
    let Some(existing) = sets.iter_mut().find(|x| x.id == set.id) else {
        sets.push(set.clone());
        return;
    };
    for drive in &set.disks {
        if !existing.disks.iter().any(|x| x.endpoint == drive.endpoint) {
            existing.disks.push(drive.clone());
        }
    }
    if existing.heal_status.is_empty() {
        existing.heal_status = set.heal_status.clone();
        existing.heal_priority = set.heal_priority.clone();
    }
    existing.total_objects += set.total_objects;
}
