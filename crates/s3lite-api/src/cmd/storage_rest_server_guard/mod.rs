//! PORT OF go-src/cmd/storage-rest-server-guard.go (417 lines)

#![warn(unused_must_use)]

mod guarded_storage;
mod guard_paths;

pub(crate) use guarded_storage::GuardedStorage;
#[cfg(test)]
pub(crate) use guard_paths::{guard_erasure_params, guard_object_paths, guard_paths, guard_versions, is_volume_root_alias};
