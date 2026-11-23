//! PORT OF go-src/cmd/erasure-sets.go (1211 lines)

#![warn(unused_must_use)]

mod sets_dsync_lockers;
mod erasure_sets;
mod erasure_sets_get_cleanup;
mod erasure_sets_get_delete;
mod erasure_sets_heal_put;
mod disk_hash;
mod formats_drives;
mod drive_connector;
mod constants;
mod erasure_sets_init;
mod format_healing;

pub use sets_dsync_lockers::SetsDsyncLockers;
pub use erasure_sets::ErasureSets;
pub use disk_hash::{
    connect_endpoint, crc_hash_mod, find_disk_index, find_disk_index_by_disk_id, hash_key,
    new_erasure_sets, sip_hash_mod,
};
pub use formats_drives::formats_to_drives_info;
pub use constants::DEFAULT_MONITOR_CONNECT_ENDPOINT_INTERVAL;
pub use erasure_sets_init::ErasureSetsInit;

