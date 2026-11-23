use crate::cmd::*;
use crate::prelude::*;
use crate::s3_client as s3c;
use parking_lot::RwLock as PLRwLock;
use crate::internal::bucket::object::lock as objectlock;
use crate::internal::http as xhttp;
use crate::{admin_types, s3_client};
use crate::internal::{amztime, auth, crypto, hash, kms, logger};
use s3lite_ctx::Ctx;
use s3lite_time::Timestamp;
use std::sync::LazyLock;
use futures::future::BoxFuture;
use s3lite_kernel::domain::kernel::pathjoin::path_join;
use std::sync::atomic::AtomicI64;
use parking_lot::RwLock;
use crate::internal::bucket::{lifecycle, replication, versioning};
use crate::internal::config::storageclass;
use crate::s3_client::pkg::{encrypt, tags};
use chrono::{DateTime, Utc};
use crate::admin_types::ProxyMetric;
use crate::cmd::replication_types::resync_status_type::ResyncStatusType;
use crate::cmd::replication_types::target_replication_resync_status::TargetReplicationResyncStatus;

/// ResyncPending - resync pending
pub const RESYNC_PENDING: ResyncStatusType = ResyncStatusType(1);

/// ResyncStarted -  resync in progress
pub const RESYNC_STARTED: ResyncStatusType = ResyncStatusType(3);

/// ResyncCompleted -  resync finished
pub const RESYNC_COMPLETED: ResyncStatusType = ResyncStatusType(4);

/// ResyncFailed -  resync failed
pub const RESYNC_FAILED: ResyncStatusType = ResyncStatusType(5);

/// ResyncCanceled - resync canceled
pub const RESYNC_CANCELED: ResyncStatusType = ResyncStatusType(2);

/// How often the start and the abort of an upload are tried.
pub(super) const UPLOAD_ATTEMPTS: usize = 3;

/// Standard headers that needs to be extracted from User metadata.
pub static STANDARD_HEADERS: LazyLock<Vec<&'static str>> = LazyLock::new(|| vec![
    xhttp::CONTENT_TYPE,
    xhttp::CACHE_CONTROL,
    xhttp::CONTENT_ENCODING,
    xhttp::CONTENT_LANGUAGE,
    xhttp::CONTENT_DISPOSITION,
    xhttp::AMZ_STORAGE_CLASS,
    xhttp::AMZ_OBJECT_TAGGING,
    xhttp::AMZ_BUCKET_REPLICATION_STATUS,
    xhttp::AMZ_OBJECT_LOCK_MODE,
    xhttp::AMZ_OBJECT_LOCK_RETAIN_UNTIL_DATE,
    xhttp::AMZ_OBJECT_LOCK_LEGAL_HOLD,
    xhttp::AMZ_TAG_COUNT,
    xhttp::AMZ_SERVER_SIDE_ENCRYPTION,
]);

pub(super) const TARGET_REPLICATION_RESYNC_STATUS_FIELDS: &[msgp::FieldDecoder<TargetReplicationResyncStatus>] = &[
    msgp::FieldDecoder { name: "st", bit: 0, decode: TargetReplicationResyncStatus::decode_field_start_time },
    msgp::FieldDecoder { name: "lst", bit: 0, decode: TargetReplicationResyncStatus::decode_field_last_update },
    msgp::FieldDecoder { name: "id", bit: 0, decode: TargetReplicationResyncStatus::decode_field_resync_id },
    msgp::FieldDecoder { name: "rdt", bit: 0, decode: TargetReplicationResyncStatus::decode_field_resync_before_date },
    msgp::FieldDecoder { name: "rst", bit: 0, decode: TargetReplicationResyncStatus::decode_field_resync_status },
    msgp::FieldDecoder { name: "fs", bit: 0, decode: TargetReplicationResyncStatus::decode_field_failed_size },
    msgp::FieldDecoder { name: "frc", bit: 0, decode: TargetReplicationResyncStatus::decode_field_failed_count },
    msgp::FieldDecoder { name: "rs", bit: 0, decode: TargetReplicationResyncStatus::decode_field_replicated_size },
    msgp::FieldDecoder { name: "rrc", bit: 0, decode: TargetReplicationResyncStatus::decode_field_replicated_count },
    msgp::FieldDecoder { name: "bkt", bit: 0, decode: TargetReplicationResyncStatus::decode_field_bucket },
    msgp::FieldDecoder { name: "obj", bit: 0, decode: TargetReplicationResyncStatus::decode_field_object },
];

/// NoResync - no resync in progress
pub const NO_RESYNC: ResyncStatusType = ResyncStatusType(0);
