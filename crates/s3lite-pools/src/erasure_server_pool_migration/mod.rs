//! PORT OF go-src/cmd/erasure-server-pool-migration.go (173 lines)

#![warn(unused_must_use)]

mod context_migration;
#[cfg(test)]
mod context_migration_tests;
mod moved_versions;
mod drive_reading;
mod drive_version_reader;
mod erasure_objects_erasure_server_pool_migration1;
mod erasure_server_pools;
mod object_copy;
#[cfg(test)]
mod object_copy_tests;
#[cfg(test)]
mod migration_paths_tests;
#[cfg(test)]
mod bucket_policy_tests;
mod meta_cache_entry_callback;
mod bucket_policy;
mod evaluated_version;
mod stop_fn;

pub use context_migration::{
    data_movement_listing, is_gone_or_overwritten, migration_object_metadata,
    migration_version_key,
};
pub use moved_versions::MovedVersions;
pub use drive_reading::DriveReading;
pub use drive_version_reader::DriveVersionReader;
pub use erasure_objects_erasure_server_pool_migration1::ErasureObjectsErasureServerPoolMigration1;
pub use object_copy::ObjectCopy;
pub use meta_cache_entry_callback::MetaCacheEntryCallback;
pub use bucket_policy::BucketPolicy;
pub use evaluated_version::EvaluatedVersion;
pub use stop_fn::StopFn;

