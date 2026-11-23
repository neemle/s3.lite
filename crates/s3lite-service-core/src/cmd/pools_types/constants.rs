use crate::cmd::*;
use crate::prelude::*;
use parking_lot::RwLock as PLRwLock;
use crate::internal::bucket::object::lock as objectlock;
use crate::internal::http as xhttp;
use s3lite_urlkit as url;
use s3lite_kernel::domain::kernel::bucketname::is_reserved_or_invalid_bucket;
use crate::{admin_types, s3_client};
use crate::internal::{auth, crypto, hash, kms, logger};
use s3lite_ctx::Ctx;
use s3lite_time::Timestamp;
use std::sync::LazyLock;
use futures::future::BoxFuture;
use s3lite_kernel::domain::kernel::pathjoin::path_join;
use std::sync::atomic::AtomicI64;
use parking_lot::RwLock;
use crate::internal::bucket::{lifecycle, replication, versioning};
use chrono::{DateTime, Utc};
use tokio::sync::mpsc;
use crate::cmd::pools_types::decom_metric::DecomMetric;
use crate::cmd::pools_types::pool_status::PoolStatus;
use crate::cmd::pools_types::pool_decommission_info::PoolDecommissionInfo;

pub const BG_HEALING_UUID: &str = "0000-0000-0000-0000";

// list all errors that can be ignore in a bucket operation.
pub static BUCKET_OP_IGNORED_ERRS: LazyLock<Vec<StorageError>> = LazyLock::new(|| {
    let mut errors: Vec<StorageError> = BASE_IGNORED_ERRS.to_vec();
    errors.push(StorageError::DiskAccessDenied);
    errors.push(StorageError::UnformattedDisk);
    errors
});

// restorePublicationDelays are the in-memory retries of a convergence after
// the one under the commit's own lock hold, see recoverRestorePublication.
pub static RESTORE_PUBLICATION_DELAYS: LazyLock<Vec<Duration>> = LazyLock::new(|| {
    vec![Duration::from_millis(100), Duration::from_secs(1), Duration::from_secs(5), Duration::from_secs(30), Duration::from_secs(2 * 60)]
});

pub const DECOM_METRIC_DECOMMISSION_BUCKET: DecomMetric = DecomMetric(0);

pub const DECOM_METRIC_DECOMMISSION_OBJECT: DecomMetric = DecomMetric(1);

pub const DECOM_METRIC_DECOMMISSION_REMOVE_OBJECT: DecomMetric = DecomMetric(2);

// list all errors that can be ignored in a bucket metadata operation.
pub static BUCKET_METADATA_OP_IGNORED_ERRS: LazyLock<Vec<StorageError>> = LazyLock::new(|| {
    let mut errors: Vec<StorageError> = BUCKET_OP_IGNORED_ERRS.clone();
    errors.push(StorageError::VolumeNotFound);
    errors
});

pub(super) const POOL_DECOMMISSION_INFO_FIELDS: &[msgp::FieldDecoder<PoolDecommissionInfo>] = &[
    msgp::FieldDecoder { name: "st", bit: 0, decode: PoolDecommissionInfo::decode_field_start_time },
    msgp::FieldDecoder { name: "ss", bit: 0, decode: PoolDecommissionInfo::decode_field_start_size },
    msgp::FieldDecoder { name: "ts", bit: 0, decode: PoolDecommissionInfo::decode_field_total_size },
    msgp::FieldDecoder { name: "cs", bit: 0, decode: PoolDecommissionInfo::decode_field_current_size },
    msgp::FieldDecoder { name: "cmp", bit: 0, decode: PoolDecommissionInfo::decode_field_complete },
    msgp::FieldDecoder { name: "fl", bit: 0, decode: PoolDecommissionInfo::decode_field_failed },
    msgp::FieldDecoder { name: "cnl", bit: 0, decode: PoolDecommissionInfo::decode_field_canceled },
    msgp::FieldDecoder { name: "bkts", bit: 0, decode: PoolDecommissionInfo::decode_field_queued_buckets },
    msgp::FieldDecoder { name: "dbkts", bit: 0, decode: PoolDecommissionInfo::decode_field_decommissioned_buckets },
    msgp::FieldDecoder { name: "bkt", bit: 0, decode: PoolDecommissionInfo::decode_field_bucket },
    msgp::FieldDecoder { name: "pfx", bit: 0, decode: PoolDecommissionInfo::decode_field_prefix },
    msgp::FieldDecoder { name: "obj", bit: 0, decode: PoolDecommissionInfo::decode_field_object },
    msgp::FieldDecoder { name: "id", bit: 0, decode: PoolDecommissionInfo::decode_field_items_decommissioned },
    msgp::FieldDecoder { name: "idf", bit: 0, decode: PoolDecommissionInfo::decode_field_items_decommission_failed },
    msgp::FieldDecoder { name: "bd", bit: 0, decode: PoolDecommissionInfo::decode_field_bytes_done },
    msgp::FieldDecoder { name: "bf", bit: 0, decode: PoolDecommissionInfo::decode_field_bytes_failed },
];

pub(super) const POOL_STATUS_FIELDS: &[msgp::FieldDecoder<PoolStatus>] = &[
    msgp::FieldDecoder { name: "id", bit: 0, decode: PoolStatus::decode_field_id },
    msgp::FieldDecoder { name: "cl", bit: 0, decode: PoolStatus::decode_field_cmd_line },
    msgp::FieldDecoder { name: "lu", bit: 0, decode: PoolStatus::decode_field_last_update },
    msgp::FieldDecoder { name: "dec", bit: 0, decode: PoolStatus::decode_field_decommission },
];
