//! PORT OF go-src/cmd/erasure-server-pool-lifecycle.go (897 lines)

#![warn(unused_must_use)]

#[cfg(test)]
mod lifecycle_tests;
#[cfg(test)]
mod version_lock_tests;
#[cfg(test)]
mod history_tests;
#[cfg(test)]
mod foreign_object_layer_tests;

mod version_lock;
mod drive_metas;
mod erasure_objects_erasure_server_pool_lifecycle1;
mod undecodable_history;
mod revision;
mod revision_tally;
mod erasure_server_pools;
mod lifecycle_all_pools;
mod migration_history;

#[cfg(test)]
pub(crate) use erasure_server_pools::pools_lifecycle_tests::UnreadableDocument;
pub use version_lock::{
    authoritative_history, lock_revisions_ordered, newest_lock_state, recheck_read_expiry,
    replication_states_agree, set_lifecycle_lock_state, shallow_version_i_ds,
};
pub use drive_metas::DriveMetas;
pub use erasure_objects_erasure_server_pool_lifecycle1::ErasureObjectsErasureServerPoolLifecycle1;
pub use undecodable_history::UndecodableHistory;
pub use lifecycle_all_pools::LifecycleAllPools;
pub use migration_history::MigrationHistory;

