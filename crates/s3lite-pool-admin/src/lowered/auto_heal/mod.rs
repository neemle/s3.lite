//! Items lowered out of `cmd/background_newdisks_heal_ops/part_02_init_auto_heal` so that the crates form a DAG (services split, phase A).

mod heal_spawn;
mod fresh_disk_healing;
mod auto_heal_error;

pub use heal_spawn::{
    check_drive_healable, error_chain_has, get_local_disks_to_heal, heal_fresh_disk,
    heal_replaced_disks, init_auto_heal, monitor_local_disks_and_heal, spawn_disk_monitor,
    spawn_fresh_disk_healing, spawn_mrf_routines,
};
pub use fresh_disk_healing::FreshDiskHealing;
pub use auto_heal_error::AutoHealError;
