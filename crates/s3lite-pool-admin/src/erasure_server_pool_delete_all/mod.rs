//! PORT OF go-src/cmd/erasure-server-pool-delete-all.go (568 lines)

#![warn(unused_must_use)]

mod delete_all_budget_t;
mod constants;
mod delete_all_copy;
mod delete_all_version;
mod erasure_server_pools_erasure_server_pool_delete_all1;
mod copies_delete;
mod pool_drives;
mod delete_all_purge;
mod erasure_server_pools_erasure_server_pool_delete_all2;
mod delete_all_writes;
mod delete_all_check;
mod erasure_objects_erasure_server_pool_delete_all1;
mod erasure_server_pools_erasure_server_pool_delete_all3;
mod erasure_objects_erasure_server_pool_delete_all2;

pub use delete_all_budget_t::DeleteAllBudgetT;
pub use constants::{DELETE_ALL_BUDGET, DELETE_ALL_RETRIES};
pub use delete_all_copy::DeleteAllCopy;
pub use delete_all_version::DeleteAllVersion;
pub use erasure_server_pools_erasure_server_pool_delete_all1::ErasureServerPoolsErasureServerPoolDeleteAll1;
pub use copies_delete::{delete_all_approved, delete_all_refuses};
pub use pool_drives::PoolDrives;
pub use delete_all_purge::DeleteAllPurge;
pub use erasure_server_pools_erasure_server_pool_delete_all2::ErasureServerPoolsErasureServerPoolDeleteAll2;
pub use delete_all_writes::DeleteAllWrites;
pub use delete_all_check::DeleteAllCheck;
pub use erasure_objects_erasure_server_pool_delete_all1::ErasureObjectsErasureServerPoolDeleteAll1;
pub use erasure_server_pools_erasure_server_pool_delete_all3::ErasureServerPoolsErasureServerPoolDeleteAll3;
pub use erasure_objects_erasure_server_pool_delete_all2::ErasureObjectsErasureServerPoolDeleteAll2;
pub use s3lite_ports::cmd::engine_vocab::DeleteAllMatch;
pub use s3lite_ports::cmd::engine_vocab::DeleteAllResult;
pub use s3lite_ports::cmd::engine_vocab::delete_all_version_id;
pub use s3lite_types::cmd::erasure_metadata_impls::tier_refuses_delete_all;


#[cfg(test)]
mod tests;
#[cfg(test)]
mod purge_tests;
