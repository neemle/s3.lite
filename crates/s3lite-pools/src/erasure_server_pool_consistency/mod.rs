//! PORT OF go-src/cmd/erasure-server-pool-consistency.go (864 lines)

#![warn(unused_must_use)]

#[cfg(test)]
mod tests;
#[cfg(test)]
mod error_object_rules_tests;
#[cfg(test)]
mod consistency_paths_tests;
#[cfg(test)]
mod migration_expiry_tests;
#[cfg(test)]
mod metadata_paths_tests;

mod error_object;
mod data_movement_check;
mod read_snapshot;
mod erasure_server_pools;
mod erasure_server_pools_metadata;
mod migration_expired_version;
mod migration_expiry;
mod heal_target;
mod heal_object_results_tests;
mod metadata_change;
mod reconciled_delete;
mod delete_batch;
mod object_lookup;
mod pool_batch;
mod reconciled_batch_delete;

pub use error_object::{
    absent_object_error, ilm_deletes_version_only, is_expired_version, merge_pool_lock_state,
    merged_pool_object_info, reduce_heal_object_results, replace_object_lock_metadata,
    replica_copies_info, shares_tier_object,
};
pub use migration_expired_version::MigrationExpiredVersion;
pub use heal_target::HealTarget;
pub use delete_batch::DeleteBatch;

