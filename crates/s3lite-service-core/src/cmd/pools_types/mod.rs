//! The vocabulary of the object layer engine that the rest of the core names (error types, metric and status values of the
//! pool operations, the process-wide constants and small helpers of the erasure layer) without depending on the engine, which
//! is the crate `s3lite-pools`.

#![warn(unused_must_use)]
#![allow(unused_imports, reason = "a pull-back target: it keeps the broad name environment of the stems its items were cut from")]

mod decom_error;
mod constants;
mod lifecycle_error;
mod multipart_listing_error;
mod delete_all_error;
mod tier_ownership_error;
mod tier_remote_tuple;
mod healing_metric;
mod buckets_timeout;
mod decom_metric;
mod rebalance_metric;
mod rebal_status;
mod pool_status;
mod rebal_save_opts;
mod replication_trust;
mod replica_trust;
mod pool_decommission_info;
mod drive_counters;
mod decom_bucket_info;

#[cfg(test)]
mod pool_status_tests;

pub use decom_error::DecomError;
pub use constants::{
    BG_HEALING_UUID, BUCKET_METADATA_OP_IGNORED_ERRS, BUCKET_OP_IGNORED_ERRS,
    DECOM_METRIC_DECOMMISSION_BUCKET, DECOM_METRIC_DECOMMISSION_OBJECT,
    DECOM_METRIC_DECOMMISSION_REMOVE_OBJECT, RESTORE_PUBLICATION_DELAYS,
};
pub use lifecycle_error::LifecycleError;
pub use multipart_listing_error::MultipartListingError;
pub use delete_all_error::DeleteAllError;
pub use tier_ownership_error::TierOwnershipError;
pub use tier_remote_tuple::TierRemoteTuple;
pub use healing_metric::HealingMetric;
pub use buckets_timeout::{
    get_online_offline_disks_stats, is_all_buckets_not_found, is_replica_trusted,
    is_server_resolvable, is_trusted_replication, list_all_buckets, list_deleted_buckets,
    new_delete_operation_timeout, new_listing_operation_timeout, new_operation_timeout,
    new_shared_lock_timeout, with_replication_trust,
};
pub use decom_metric::DecomMetric;
pub use rebalance_metric::RebalanceMetric;
pub use rebal_status::RebalStatus;
pub use pool_status::PoolStatus;
pub use rebal_save_opts::RebalSaveOpts;
pub use replication_trust::ReplicationTrust;
pub use replica_trust::ReplicaTrust;
pub use pool_decommission_info::PoolDecommissionInfo;
pub use decom_bucket_info::DecomBucketInfo;

use constants::{POOL_DECOMMISSION_INFO_FIELDS, POOL_STATUS_FIELDS};
use drive_counters::{DriveCounters};

#[cfg(test)]
mod pool_decommission_info_tests;

#[cfg(test)]
mod buckets_timeout_tests;

#[cfg(test)]
mod pool_vocabulary_tests;
