//! madmin-go shim: heal-commands.go (heal API types)

#![warn(unused_must_use)]

mod heal_scan_mode;
mod constants;
mod heal_opts;
mod heal_start_success;
mod heal_stop_success;
mod heal_item_type;
mod heal_drive_info;
mod heal_result_drives;
mod zero_usize;
mod heal_result_item;
mod healing_disk;
mod set_status;
mod mrf_status;
mod bg_heal_state;

pub use heal_scan_mode::HealScanMode;
pub use constants::{
    DRIVE_STATE_CORRUPT, DRIVE_STATE_FAULTY, DRIVE_STATE_MISSING, DRIVE_STATE_OFFLINE,
    DRIVE_STATE_OK, DRIVE_STATE_PERMISSION, DRIVE_STATE_ROOT_MOUNT, DRIVE_STATE_UNFORMATTED,
    DRIVE_STATE_UNKNOWN, HEAL_DEEP_SCAN, HEAL_ITEM_BUCKET, HEAL_ITEM_BUCKET_METADATA,
    HEAL_ITEM_METADATA, HEAL_ITEM_OBJECT, HEAL_NORMAL_SCAN, HEAL_UNKNOWN_SCAN,
};
pub use heal_opts::HealOpts;
pub use heal_start_success::HealStartSuccess;
pub use heal_stop_success::HealStopSuccess;
pub use heal_item_type::HealItemType;
pub use heal_drive_info::HealDriveInfo;
pub use heal_result_drives::HealResultDrives;
pub use heal_result_item::HealResultItem;
pub use healing_disk::HealingDisk;
pub use set_status::SetStatus;
pub use mrf_status::MRFStatus;
pub use bg_heal_state::BgHealState;

use zero_usize::{count_state, is_zero_usize, merge_set, push_missing};
