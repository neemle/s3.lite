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
use crate::cmd::replication_types::replication_action::ReplicationAction;

/// replicatedTargetInfo struct represents replication info on a target
#[derive(Debug, Clone, Default)]
pub struct ReplicatedTargetInfo {
    pub arn: String,
    pub size: i64,
    pub duration: Duration,
    pub replication_action: ReplicationAction, // full or metadata only
    pub op_type: replication::Type,            // whether incoming replication, existing object, healing etc..
    pub replication_status: replication::StatusType,
    pub prev_replication_status: replication::StatusType,
    pub version_purge_status: VersionPurgeStatusType,
    pub resync_timestamp: String,
    pub replication_resynced: bool, // true only if resync attempted for this target
    pub endpoint: String,
    pub secure: bool,
    pub err: Option<Arc<Error>>, // replication error if any
}

impl ReplicatedTargetInfo {
    /// Empty returns true for a target if arn is empty
    pub fn empty(&self) -> bool {
        self.arn.is_empty()
    }
}
