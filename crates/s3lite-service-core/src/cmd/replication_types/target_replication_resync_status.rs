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

/// TargetReplicationResyncStatus status of resync of bucket for a specific target
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct TargetReplicationResyncStatus {
    #[serde(rename = "startTime", alias = "st")]
    pub start_time: Timestamp,
    #[serde(rename = "lastUpdated", alias = "lst")]
    pub last_update: Timestamp,
    /// Resync ID assigned to this reset
    #[serde(rename = "resyncID", alias = "id")]
    pub resync_id: String,
    /// ResyncBeforeDate - resync all objects created prior to this date
    #[serde(rename = "resyncBeforeDate", alias = "rdt")]
    pub resync_before_date: Timestamp,
    /// Status of resync operation
    #[serde(rename = "resyncStatus", alias = "rst")]
    pub resync_status: ResyncStatusType,
    /// Failed size in bytes
    #[serde(rename = "failedReplicationSize", alias = "fs")]
    pub failed_size: i64,
    /// Total number of failed operations
    #[serde(rename = "failedReplicationCount", alias = "frc")]
    pub failed_count: i64,
    /// Completed size in bytes
    #[serde(rename = "completedReplicationSize", alias = "rs")]
    pub replicated_size: i64,
    /// Total number of failed operations
    #[serde(rename = "replicationCount", alias = "rrc")]
    pub replicated_count: i64,
    /// Last bucket/object replicated.
    #[serde(skip, default)]
    pub bucket: String, // json:"-" msg:"bkt"
    #[serde(skip, default)]
    pub object: String, // json:"-" msg:"obj"
    #[serde(skip, default)]
    pub error: Option<Arc<Error>>, // json:"-" msg:"-"
}
