//! Receiver-side purge barrier for delete markers (upstream #217; design spec node 9fc740f2, DOS-87).
//!
//! A purged delete marker must not come back through a creation that was already on its way (queued, in MRF, or sent
//! by another site). Every site that physically removes a marker of a replicated bucket therefore writes a small
//! durable record under the bucket's system prefix, while it still holds the object lock; a replicated marker
//! creation of the same VersionID checks the record under the same lock and is answered as done without writing.
//! The record doubles as the durable queue of the residue heal: a purge that a write quorum acknowledged while a
//! minority of drives was down leaves marker copies there, and the scanner sweeper re-queues their heal until every
//! drive of every pool lacks the version (the in-memory MRF entry does not survive a crash).
//!
//! Additive on-disk state only: a new object under `buckets/<bucket>/.purged-markers/` of the system bucket, which
//! older nodes never read.
#![warn(unused_must_use)]
use anyhow::Result;
use crate::erasure_server_pool::ErasureServerPools;
use s3lite_config::internal::config;
use s3lite_erasure::env::EngineHost;
use s3lite_etcd::cmd::ConfigError;
use s3lite_kernel::domain::kernel::objnames::decode_dir_object;
use s3lite_metacache::host::MetacacheHost;
use s3lite_ports::cmd::object_api_interface::ObjectOptions;
use s3lite_ports::ports::cluster::PeerS3Client;
use s3lite_ports::ports::locking::{NetLocker, RWLocker};
use s3lite_ports::ports::object::{ListObjectsArgs, ObjectLayer};
use s3lite_s3client::pkg::set;
use s3lite_service_core::cmd::{buckets, delete_config, read_config, save_config};
use s3lite_service_core::cmd::logging::repl_log_if;
use s3lite_service_core::cmd::replication_types::get_replication_config;
use s3lite_types::cmd::ObjectInfo;
use s3lite_types::cmd::bucket_options::BucketOptions;
use s3lite_types::reloc::misc::MAX_OBJECT_LIST;
use s3lite_types::reloc::usage_cache::LegacyUsageCache;
use s3lite_types::reloc::xl_consts::NULL_VERSION_ID;
use s3lite_xl_storage::cmd::rename;
use serde::{Deserialize, Serialize};
use std::time::Duration;
use base64::Engine as _;
use s3lite_erasure::prelude::ReaderPtr as _;
use s3lite_erasure::prelude::ReqInfoPtr as _;
use s3lite_erasure::prelude::Store as _;
use s3lite_erasure::prelude::Type as _;
use s3lite_metacache::prelude::ReaderPtr as _;
use s3lite_metacache::prelude::ReqInfoPtr as _;
use s3lite_metacache::prelude::Store as _;
use s3lite_metacache::prelude::Type as _;
use s3lite_ports::prelude::ReaderPtr as _;
use s3lite_ports::prelude::ReqInfoPtr as _;
use s3lite_ports::prelude::Store as _;
use s3lite_ports::prelude::Type as _;
use s3lite_rpc_client::prelude::ReqInfoPtr as _;
use s3lite_service_core::cmd::Type as _;
use s3lite_service_core::internal::logger::ReqInfoPtr as _;
use s3lite_service_core::prelude::ReaderPtr as _;
use s3lite_service_core::prelude::Store as _;
use s3lite_service_core::prelude::Type as _;
use s3lite_types::prelude::ReaderPtr as _;
use s3lite_types::prelude::ReqInfoPtr as _;
use s3lite_types::prelude::Store as _;
use s3lite_types::prelude::Type as _;
use s3lite_xl_storage::prelude::ReaderPtr as _;
use s3lite_xl_storage::prelude::ReqInfoPtr as _;
use s3lite_xl_storage::prelude::Store as _;
use s3lite_xl_storage::prelude::Type as _;
use s3lite_ctx::Ctx;
use crate::internal::bucket::replication;
use sha2::{Digest, Sha256};

/// purgeRecordRetention is how long a confirmed record keeps rejecting a late creation (covers the replication
/// retry horizon). An unconfirmed record is never reclaimed: its heal has not converged.
pub const PURGE_RECORD_RETENTION: Duration = Duration::from_secs(30 * 24 * 3600);

/// purgedMarkersDir is the name of the record directory under the bucket's system prefix.
pub const PURGED_MARKERS_DIR: &str = ".purged-markers";

/// purgeRecord is the body of one record.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename = "purgeRecord")]
pub struct PurgeRecord {
    pub object: String,
    #[serde(rename = "versionId")]
    pub version_id: String,
    #[serde(rename = "purgedAt")]
    /// purgedAt is the unix time (nanoseconds) at which the marker was physically removed.
    pub purged_at: i64,
    /// confirmed is set once every drive of every pool was seen without the version.
    pub confirmed: bool,
}

/// sweepAction is what the sweeper does with one record.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SweepAction {
    Keep,
    Verify,
    Reclaim,
}

impl PurgeRecord {
    pub fn new(object: &str, version_id: &str, now: i64) -> PurgeRecord {
        PurgeRecord { object: object.to_string(), version_id: version_id.to_string(), purged_at: now, confirmed: false }
    }

    pub fn encode(&self) -> Vec<u8> {
        serde_json::to_vec(self).unwrap_or_default()
    }

    pub fn decode(buffer: &[u8]) -> Result<PurgeRecord> {
        Ok(serde_json::from_slice(buffer)?)
    }

    /// action decides, from the record and the clock alone, what the sweeper does: an unconfirmed record is verified
    /// again, a confirmed one is reclaimed only after the retention, never earlier.
    pub fn action(&self, now: i64) -> SweepAction {
        if !self.confirmed {
            return SweepAction::Verify;
        }
        if now.saturating_sub(self.purged_at) > PURGE_RECORD_RETENTION.as_nanos() as i64 {
            return SweepAction::Reclaim;
        }
        SweepAction::Keep
    }
}

/// purgeRecordPrefix is the system-bucket prefix of the records of one bucket.
pub fn purge_record_prefix(bucket: &str) -> String {
    format!("{BUCKET_META_PREFIX}/{bucket}/{PURGED_MARKERS_DIR}/")
}

/// purgeRecordPath is the system-bucket path of the record of one version (the object name is hashed: it can hold
/// any character and be long).
pub fn purge_record_path(bucket: &str, object: &str, version_id: &str) -> String {
    let h = hex::encode(Sha256::digest(object.as_bytes()));
    format!("{}{}/{}", purge_record_prefix(bucket), h, version_id)
}

/// creationBarred reports whether a delete is a replicated creation of a marker with an addressable VersionID, the
/// only request the barrier can reject. The null version is excluded: its ID is reused by later null markers.
pub fn creation_barred(options: &ObjectOptions) -> bool {
    options.replication_request && options.delete_marker && !options.version_id.is_empty() && options.version_id != NULL_VERSION_ID
}

/// recordsPurge reports whether the result of a delete is the physical removal of a delete marker that the barrier
/// must remember: a purge (see `ObjectOptions::isVersionPurge`) that removed a marker and is not a pending purge
/// still waiting for its replication.
pub fn records_purge(purge: bool, res: &ObjectInfo) -> bool {
    let pending = res.version_purge_status == *replication::VERSION_PURGE_PENDING || res.version_purge_status == *replication::VERSION_PURGE_FAILED;
    purge && res.delete_marker && !pending
}

/// keepsBarrier reports whether a purge is recorded: the bucket is configured for replication, or the purge came in
/// as a replication request (its sender may create the marker again).
pub fn keeps_barrier(configured: bool, received: bool) -> bool {
    configured || received
}

pub fn unix_nanos() -> i64 {
    chrono::Utc::now().timestamp_nanos_opt().unwrap_or(0)
}

impl ErasureServerPools {
    /// deleteObjectWithBarrier is `DeleteObject_locked` plus the purge barrier. The caller holds the object lock.
    pub async fn delete_object_with_barrier(&self, ctx: &Ctx, bucket: &str, object: &str, options: ObjectOptions) -> Result<ObjectInfo> {
        if creation_barred(&options) {
            match self.purge_record_exists(ctx, bucket, object, &options.version_id).await {
                Ok(true) => return Ok(barred_creation(object, &options)),
                Ok(false) => {}
                Err(error) => return Err(error),
            }
        }
        let (purge, version_id, received) = (options.is_version_purge(), options.version_id.clone(), options.replication_request);
        let res = self.delete_object_locked(ctx, bucket, object, options).await;
        if let Ok(oi) = &res
            && records_purge(purge, oi) {
                self.write_purge_record(ctx, bucket, object, (&version_id, received)).await;
            }
        res
    }

    async fn purge_record_exists(&self, ctx: &Ctx, bucket: &str, object: &str, version_id: &str) -> Result<bool> {
        match read_config(ctx, self, &purge_record_path(bucket, object, version_id)).await {
            Ok(_) => Ok(true),
            Err(error) if s3lite_errkit::has(&error, &ConfigError::NotFound) => Ok(false),
            Err(error) => Err(error),
        }
    }

    /// writePurgeRecord remembers the purge of a marker of a replicated bucket: one with a replication configuration,
    /// or one that received the purge as a replication request (the target of a one-way bucket replication has no
    /// configuration, yet it is the side a late creation arrives at). The purge is committed already, so a failure is
    /// logged, not returned.
    async fn write_purge_record(&self, ctx: &Ctx, bucket: &str, object: &str, purged: (&str, bool)) {
        let (version_id, received) = purged;
        match get_replication_config(self.deps.buckets, ctx, bucket).await {
            Ok(config) if keeps_barrier(config.is_some(), received) => {}
            Ok(_) => return,
            Err(error) => return repl_log_if(ctx, error, &[]),
        }
        let rec = PurgeRecord::new(object, version_id, unix_nanos());
        if let Err(error) = save_config(ctx, self, &purge_record_path(bucket, object, version_id), &rec.encode()).await {
            repl_log_if(ctx, error, &[]);
        }
    }
}

/// barredCreation is the answer to a creation that the barrier rejected: done, with the identity of the marker.
fn barred_creation(object: &str, options: &ObjectOptions) -> ObjectInfo {
    ObjectInfo {
        name: decode_dir_object(object),
        version_id: options.version_id.clone(),
        delete_marker: true,
        mod_time: options.m_time,
        ..Default::default()
    }
}

/// sweepPurgedMarkers is one pass of the residue heal over every bucket; the scanner leader runs it once per cycle.
pub async fn sweep_purged_markers(ctx: &Ctx, erasure_server_pools: &ErasureServerPools) {
    let buckets = match erasure_server_pools.list_buckets(ctx, BucketOptions::default()).await {
        Ok(b) => b,
        Err(error) => return repl_log_if(ctx, error, &[]),
    };
    for b in buckets.iter() {
        if ctx.is_cancelled() {
            return;
        }
        sweep_bucket_records(ctx, erasure_server_pools, &b.name).await;
    }
}

async fn sweep_bucket_records(ctx: &Ctx, erasure_server_pools: &ErasureServerPools, bucket: &str) {
    let prefix = purge_record_prefix(bucket);
    let mut marker = String::new();
    loop {
        let args = ListObjectsArgs { bucket: ObjectLayer::sys_dirs(erasure_server_pools).meta(), prefix: &prefix, marker: &marker, delimiter: "", max_keys: MAX_OBJECT_LIST as i32 };
        let Ok(page) = ObjectLayer::list_objects(erasure_server_pools, ctx, args).await else {
            return;
        };
        for o in page.objects.iter() {
            sweep_record(ctx, erasure_server_pools, bucket, &o.name).await;
        }
        if !page.is_truncated {
            return;
        }
        marker = page.next_marker.clone();
    }
}

async fn sweep_record(ctx: &Ctx, erasure_server_pools: &ErasureServerPools, bucket: &str, path: &str) {
    let Ok(buffer) = read_config(ctx, erasure_server_pools, path).await else { return };
    let Ok(rec) = PurgeRecord::decode(&buffer) else { return };
    match rec.action(unix_nanos()) {
        SweepAction::Keep => {}
        SweepAction::Reclaim => {
            let _ = delete_config(ctx, erasure_server_pools, path).await;
        }
        SweepAction::Verify => verify_purged(ctx, erasure_server_pools, bucket, path, rec).await,
    }
}

/// verifyPurged looks, under the object lock, for copies of the purged marker on any drive of any pool. Where there
/// are some, the heal is queued again; when there are none the record is marked confirmed.
async fn verify_purged(ctx: &Ctx, erasure_server_pools: &ErasureServerPools, bucket: &str, path: &str, mut rec: PurgeRecord) {
    let lk = erasure_server_pools.new_object_ns_lock(bucket, &rec.object);
    let Ok(lkctx) = lk.get_lock(ctx, &erasure_server_pools.deps.operation_timeout).await else { return };
    let mut gone = true;
    for pool in erasure_server_pools.server_pools.iter() {
        let set = pool.get_hashed_set(&rec.object);
        let (absent, _) = set.confirm_version_absent(&lkctx.context(), bucket, &rec.object, &rec.version_id).await;
        if !absent {
            set.add_partial(bucket, &rec.object, &rec.version_id);
            gone = false;
        }
    }
    if gone {
        rec.confirmed = true;
        if let Err(error) = save_config(ctx, erasure_server_pools, path, &rec.encode()).await {
            repl_log_if(ctx, error, &[]);
        }
    }
    lk.unlock_exclusive(lkctx);
}

