//! The vocabulary of the object layer engine that the rest of the core names (error types, metric and status values of the
//! pool operations, the process-wide constants and small helpers of the erasure layer) without depending on the engine, which
//! is the crate `s3lite-pools`.
#![warn(unused_must_use)]
#![allow(unused_imports, reason = "a pull-back target: it keeps the broad name environment of the stems its items were cut from")]
use super::*;
use crate::prelude::*;
use crate::admin_types;
use crate::internal::auth;
use s3lite_ctx::Ctx;
use s3lite_time::Timestamp;
use std::sync::LazyLock;
use futures::future::BoxFuture;
use crate::s3_client;
use s3lite_kernel::domain::kernel::pathjoin::path_join;
use std::sync::atomic::AtomicI64;
use parking_lot::RwLock as PLRwLock;
use parking_lot::RwLock;
use crate::internal::bucket::lifecycle;
use crate::internal::bucket::versioning;
use crate::internal::bucket::replication;
use crate::internal::bucket::object::lock as objectlock;
use crate::internal::logger;
use crate::internal::crypto;
use crate::internal::hash;
use crate::internal::http as xhttp;
use crate::internal::kms;
use chrono::{DateTime, Utc};
use tokio::sync::mpsc;
use s3lite_urlkit as url;

#[derive(Clone, Debug, Default)]
pub struct DecomError {
    pub err: String,
}

impl std::fmt::Display for DecomError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.err)
    }
}

impl std::error::Error for DecomError {}

pub const BG_HEALING_UUID: &str = "0000-0000-0000-0000";

// NewBgHealSequence creates a background healing sequence
// operation which scans all objects and heal them.
pub fn new_bg_heal_sequence(app: &'static AppState) -> Arc<HealSequence> {
    let req_info = logger::ReqInfo { api: "BackgroundHeal".to_string(), ..Default::default() };
    let ctx = logger::set_req_info(&GLOBAL_CONTEXT, req_info).child();

    let (sender, receiver) = mpsc::channel(1); // TODO(port): unbuffered Go channel; tokio mpsc needs capacity >= 1

    Arc::new(HealSequence {
        object: String::new(),
        client_address: String::new(),
        force_started: false,
        traverse_and_heal_done_ch: HealDoneCh { tx: parking_lot::Mutex::new(Some(sender)), rx: tokio::sync::Mutex::new(receiver) },
        mutex: parking_lot::RwLock::new(background_heal_state()),
        start_time: utc_now(),
        client_token: BG_HEALING_UUID.to_string(),
        // run-background heal with reserved bucket
        bucket: SYS_RESERVED_BUCKET.to_string(),
        cancel_ctx: ctx.clone(),
        ctx,
        report_progress: false,
        heal: &app.heal,
        app,
    })
}

// LifecycleError - a lifecycle action that does not apply.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, thiserror::Error)]
pub enum LifecycleError {
    /// An ordinary ILM rejection is not evidence that the version is absent. In
    /// particular it must not acknowledge a pending replication purge.
    #[error("lifecycle expiry no longer applies")]
    LifecycleNotApplicable,
    #[error("invalid storage class")]
    InvalidStorageClass,
}

// Multipart listing failures.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, thiserror::Error)]
pub enum MultipartListingError {
    #[error("multipart upload identity is invalid")]
    MultipartListingIdentity,
}

// DeleteAllError - why a purge of all versions of an object stops.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, thiserror::Error)]
pub enum DeleteAllError {
    /// DeleteAllError::DeleteAllBudget: the purge stopped at its budget, before the
    /// latest version.
    #[error("purge of all versions stopped at its budget")]
    DeleteAllBudget,
    /// DeleteAllError::DeleteAllChanged: the version a batch expiry matched is no longer
    /// the latest version of the key.
    #[error("lifecycle expiry no longer applies: the latest version changed")]
    DeleteAllChanged,
    /// DeleteAllError::DeleteAllTiered: a version of the key is in a remote tier. Removing
    /// all versions is left to a later release, which hands the remote
    /// objects to the tier cleanup.
    #[error("lifecycle expiry no longer applies: a version is transitioned")]
    DeleteAllTiered,
}

// Tier ownership failures.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, thiserror::Error)]
pub enum TierOwnershipError {
    #[error("tier ownership history is unavailable")]
    TierOwnershipUnavailable,
    #[error("remote tier object still has a live reference")]
    TierStillReferenced,
}

// tierRemoteTuple is the complete identity of an object in a remote tier.
// The tier name is part of the identity: configuring a new backend under a
// different name must not make an old free record point at it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TierRemoteTuple {
    pub tier: String,
    pub object: String,
    pub version_id: String,
}

impl TierRemoteTuple {
    pub fn equal(&self, other: &TierRemoteTuple) -> bool {
        self == other
    }
}

// PoolObjInfo represents the state of current object version per pool
#[derive(Clone)]
pub struct PoolObjInfo {
    pub index: usize,
    pub obj_info: ObjectInfo,
    pub err: Option<s3lite_errkit::Shared>,
}

impl Default for PoolObjInfo {
    fn default() -> Self {
        PoolObjInfo { index: 0, obj_info: ObjectInfo::default(), err: None }
    }
}

// lockRevisionTime parses the timestamp of an Object Lock revision. Unlike
// olderThan, a missing, malformed or zero timestamp orders nothing.
pub fn lock_revision_time(stamp: &str) -> (Timestamp, bool) {
    match DateTime::parse_from_rfc3339(stamp) {
        Ok(parsed) => {
            let revision_time = Timestamp(parsed.with_timezone(&Utc));
            let valid = !revision_time.is_zero();
            (revision_time, valid)
        }
        Err(_) => (time_zero(), false),
    }
}

pub type HealingMetric = u8;

pub fn is_trusted_replication(ctx: &Ctx) -> bool {
    let trusted: bool = ctx.value::<ReplicationTrust>().is_some_and(|trust| trust.0);
    trusted
}

pub fn is_replica_trusted(ctx: &Ctx) -> bool {
    let trusted: bool = ctx.value::<ReplicaTrust>().is_some_and(|trust| trust.0);
    trusted
}

// list all errors that can be ignore in a bucket operation.
pub static BUCKET_OP_IGNORED_ERRS: LazyLock<Vec<StorageError>> = LazyLock::new(|| {
    let mut errors: Vec<StorageError> = BASE_IGNORED_ERRS.to_vec();
    errors.push(StorageError::DiskAccessDenied);
    errors.push(StorageError::UnformattedDisk);
    errors
});

// isAllBucketsNotFound will return true if all the errors are either StorageError::FileNotFound
// or StorageError::FileCorrupt
// A 0 length slice will always return false.
pub fn is_all_buckets_not_found(errs: &[Option<Error>]) -> bool {
    if errs.is_empty() {
        return false;
    }
    let mut not_found_count = 0;
    for err in errs.iter().flatten() {
        if s3lite_errkit::has(err, &StorageError::VolumeNotFound) {
            not_found_count += 1;
        } else if is_err_bucket_not_found(err) {
            not_found_count += 1;
        }
    }
    errs.len() == not_found_count
}

// listAllBuckets lists all buckets from all disks. It also
// returns the occurrence of each buckets in all disks
pub async fn list_all_buckets(ctx: &Ctx, storage_disks: &[Option<Arc<dyn StorageAPI>>], heal_buckets: &dashmap::DashMap<String, VolInfo>, read_quorum: i64, sys_dirs: &SysDirs) -> Result<()> {
    // TODO(port): Go uses errgroup.WithNErrs + g.Go; emulated with join_all
    let listings = storage_disks.iter().map(|disk| count_volumes_of_disk(ctx, disk.as_ref(), heal_buckets, sys_dirs));
    let mut gerrs: Vec<Option<Error>> = futures::future::join_all(listings).await;
    if let Some(err) = reduce_read_quorum_errs(ctx, &mut gerrs, &s3lite_errkit::as_matchers(&BUCKET_METADATA_OP_IGNORED_ERRS[..]), read_quorum) {
        return Err(err);
    }

    heal_buckets.retain(|_, vol_info| (vol_info.count as i64) >= read_quorum);

    Ok(())
}

// listDeletedBuckets lists deleted buckets from all disks.
pub async fn list_deleted_buckets(ctx: &Ctx, storage_disks: &[Option<Arc<dyn StorageAPI>>], del_buckets: &dashmap::DashMap<String, VolInfo>, read_quorum: usize, sys_dirs: &SysDirs) -> Result<()> {
    // TODO(port): errgroup.WithNErrs + g.Go emulated with join_all
    let futs = (0..storage_disks.len()).map(|index| async move {
        let Some(disk) = &storage_disks[index] else {
            // we ignore disk not found errors
            return None;
        };
        let vols_info = match disk.list_dir(ctx, "".to_string(), StoragePath::new(sys_dirs.meta().to_string(), (path_join(&[BUCKET_META_PREFIX, DELETED_BUCKETS_PREFIX])).to_string()), -1).await {
            Ok(names) => names,
            Err(err) => {
                if s3lite_errkit::has(&err, &StorageError::FileNotFound) {
                    return None;
                }
                return Some(err);
            }
        };
        for vol_name in &vols_info {
            if let Ok(mut vi) = disk.stat_vol(ctx, (path_join(&[sys_dirs.meta(), BUCKET_META_PREFIX, DELETED_BUCKETS_PREFIX, vol_name])).to_string()).await {
                vi.name = vol_name.strip_suffix(SLASH_SEPARATOR).unwrap_or(vol_name).to_string();
                del_buckets.insert(vol_name.clone(), vi);
            }
        }
        None
    });
    let mut errs: Vec<Option<Error>> = futures::future::join_all(futs).await;
    match reduce_read_quorum_errs(ctx, &mut errs, &s3lite_errkit::as_matchers(&BUCKET_METADATA_OP_IGNORED_ERRS[..]), read_quorum as i64) {
        Some(err) => Err(err),
        None => Ok(()),
    }
}

// triggerExpiryAndRepl applies lifecycle and replication actions on the listing
// It returns true if the listing is non-versioned and the given object is expired.
pub fn trigger_expiry_and_repl(app: &'static AppState, ctx: &Ctx, options: &ListPathOptions, entry: &mut MetaCacheEntry) -> bool {
    let versioned = options.versioning.as_ref().is_some_and(|versioning| versioning.versioned(&entry.name));
    let Some(skip) = latest_is_expired(app, ctx, options, entry, versioned) else { return false };

    let Ok(file_versions) = entry.file_info_versions(&options.bucket) else { return skip };

    // Expire all versions if needed, if not attempt to queue for replication.
    for version in file_versions.versions.iter() {
        let object_info = version.to_object_info(&app.cfg, &options.bucket, &entry.name, versioned);

        if queue_expiry(app, ctx, options, &object_info) {
            continue;
        } // queue version for replication upon expired restored copies if needed.

        trigger_block_on(enqueue_replication_heal(app, ctx, object_info, options.replication.clone(), 0));
    }
    skip
}

pub fn get_online_offline_disks_stats(disks_info: &[admin_types::Disk]) -> (admin_types::BackendDisks, admin_types::BackendDisks) {
    let mut counters = DriveCounters::new(disks_info);
    for disk in disks_info {
        counters.record(disk);
    }

    let root_disk_count = disks_info.iter().filter(|disk| disk.root_disk).count();

    // Count offline disks as well to ensure consistent
    // reportability of offline drives on local setups.
    if disks_info.len() != root_disk_count + counters.offline.sum() as usize {
        counters.reclassify_root_disks(disks_info);
    }
    (counters.online, counters.offline)
}

// isServerResolvable - checks if the endpoint is resolvable
// by sending a naked HTTP request with liveness checks.
pub async fn is_server_resolvable(infra: &InfraState, endpoint: &Endpoint, timeout: Duration) -> Result<()> {
    let server_url = url::URL {
        scheme: endpoint.scheme.clone(),
        host: endpoint.host.clone(),
        path: path_join(&[HEALTH_CHECK_PATH_PREFIX, HEALTH_CHECK_LIVENESS_PATH]),
        ..Default::default()
    };

    let transport = infra.internode_transport.read().clone().unwrap_or_else(|| xhttp::DEFAULT_TRANSPORT.clone());

    let ctx = GLOBAL_CONTEXT.with_timeout(timeout);

    // Indicate that the liveness check for a peer call
    let req = http::Request::get(server_url.string()).header(xhttp::SRV_PEER_CALL, "true").body(Bytes::new())?;

    xhttp::round_trip_ctx(&*transport, &ctx, req).await?;

    ctx.cancel();
    Ok(())
}

/// The default of `globalDeleteOperationTimeout`.
pub fn new_delete_operation_timeout() -> Arc<DynamicTimeout> {
    new_dynamic_timeout(Duration::from_secs(5 * 60), Duration::from_secs(60))
}

/// The default of `globalListingOperationTimeout`: its own failure history and a five-second caller budget.
pub fn new_listing_operation_timeout() -> Arc<DynamicTimeout> {
    new_dynamic_timeout(Duration::from_secs(5), Duration::from_secs(5))
}

/// The default of `globalOperationTimeout`.
pub fn new_operation_timeout() -> Arc<DynamicTimeout> {
    new_dynamic_timeout(Duration::from_secs(10 * 60), Duration::from_secs(5 * 60))
}

/// The default of `sharedLockTimeout`.
pub fn new_shared_lock_timeout() -> Arc<DynamicTimeout> {
    new_dynamic_timeout_with_opts(DynamicTimeoutOpts {
        timeout: Duration::from_secs(30),
        minimum: Duration::from_secs(10),
        retry_interval: Duration::from_secs(60),
    })
}

// restorePublicationDelays are the in-memory retries of a convergence after
// the one under the commit's own lock hold, see recoverRestorePublication.
pub static RESTORE_PUBLICATION_DELAYS: LazyLock<Vec<Duration>> = LazyLock::new(|| {
    vec![Duration::from_millis(100), Duration::from_secs(1), Duration::from_secs(5), Duration::from_secs(30), Duration::from_secs(2 * 60)]
});

pub const DECOM_METRIC_DECOMMISSION_BUCKET: DecomMetric = DecomMetric(0);

pub const DECOM_METRIC_DECOMMISSION_OBJECT: DecomMetric = DecomMetric(1);

pub const DECOM_METRIC_DECOMMISSION_REMOVE_OBJECT: DecomMetric = DecomMetric(2);

//msgp:ignore decomMetric
//go:generate stringer -type=decomMetric -trimprefix=decomMetric $GOFILE
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct DecomMetric(pub u8);

// go:generate stringer -type=rebalanceMetric -trimprefix=rebalanceMetric $GOFILE
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct RebalanceMetric(pub u8);

// go:generate stringer -type=rebalStatus -trimprefix=rebal $GOFILE
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename = "rebalStatus")]
pub struct RebalStatus(pub u8);

// PoolStatus captures current pool status
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct PoolStatus {
    #[serde(rename = "id")]
    pub id: i32,
    #[serde(rename = "cmdline")]
    pub cmd_line: String,
    #[serde(rename = "lastUpdate")]
    pub last_update: Timestamp,
    #[serde(rename = "decommissionInfo", skip_serializing_if = "Option::is_none", default)]
    pub decommission: Option<PoolDecommissionInfo>,
}

impl Default for PoolStatus {
    fn default() -> Self {
        PoolStatus { id: 0, cmd_line: String::new(), last_update: time_zero(), decommission: None }
    }
}

impl PoolStatus {
    // Clone returns a copy of PoolStatus
    pub fn duplicate(&self) -> PoolStatus {
        PoolStatus {
            id: self.id,
            cmd_line: self.cmd_line.clone(),
            last_update: self.last_update,
            decommission: self.decommission.as_ref().map(PoolDecommissionInfo::duplicate),
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct RebalSaveOpts(pub u8);

/// Context values: whether the request carries a trusted replication marker / comes from a trusted replica.
#[derive(Clone, Copy, Default, PartialEq, Eq, Debug)]
pub struct ReplicationTrust(pub bool);

#[derive(Clone, Copy, Default, PartialEq, Eq, Debug)]
pub struct ReplicaTrust(pub bool);

// PoolDecommissionInfo currently decommissioning information
// TODO(port): msgp keys (`msg:"st"` ...) are not representable together with the json names; json names are used.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct PoolDecommissionInfo {
    #[serde(rename = "startTime")]
    pub start_time: Timestamp,
    #[serde(rename = "startSize")]
    pub start_size: i64,
    #[serde(rename = "totalSize")]
    pub total_size: i64,
    #[serde(rename = "currentSize")]
    pub current_size: i64,

    #[serde(rename = "complete")]
    pub complete: bool,
    #[serde(rename = "failed")]
    pub failed: bool,
    #[serde(rename = "canceled")]
    pub canceled: bool,

    // Internal information.
    #[serde(skip)] // Go: `json:"-"`
    pub queued_buckets: Vec<String>,
    #[serde(skip)] // Go: `json:"-"`
    pub decommissioned_buckets: Vec<String>,

    // Last bucket/object decommissioned.
    #[serde(skip)] // Go: `json:"-"`
    pub bucket: String,
    // Captures prefix that is currently being
    // decommissioned inside the 'Bucket'
    #[serde(skip)] // Go: `json:"-"`
    pub prefix: String,
    #[serde(skip)] // Go: `json:"-"`
    pub object: String,

    // Verbose information
    #[serde(rename = "objectsDecommissioned")]
    pub items_decommissioned: i64,
    #[serde(rename = "objectsDecommissionedFailed")]
    pub items_decommission_failed: i64,
    #[serde(rename = "bytesDecommissioned")]
    pub bytes_done: i64,
    #[serde(rename = "bytesDecommissionedFailed")]
    pub bytes_failed: i64,
}

// Go's zero time.Time is 0001-01-01T00:00:00Z (the default Time), and it is what the admin API
// reports for the start time of a pool without a decommission.
impl Default for PoolDecommissionInfo {
    fn default() -> Self {
        PoolDecommissionInfo {
            start_time: time_zero(),
            start_size: 0,
            total_size: 0,
            current_size: 0,
            complete: false,
            failed: false,
            canceled: false,
            queued_buckets: Vec::new(),
            decommissioned_buckets: Vec::new(),
            bucket: String::new(),
            prefix: String::new(),
            object: String::new(),
            items_decommissioned: 0,
            items_decommission_failed: 0,
            bytes_done: 0,
            bytes_failed: 0,
        }
    }
}

impl PoolDecommissionInfo {
    // Clone make a copy of PoolDecommissionInfo
    // (Go tolerates a nil receiver; callers map over the Option instead)
    pub fn duplicate(&self) -> PoolDecommissionInfo {
        PoolDecommissionInfo {
            start_time: self.start_time,
            start_size: self.start_size,
            total_size: self.total_size,
            current_size: self.current_size,
            complete: self.complete,
            failed: self.failed,
            canceled: self.canceled,
            queued_buckets: self.queued_buckets.clone(),
            decommissioned_buckets: self.decommissioned_buckets.clone(),
            bucket: self.bucket.clone(),
            prefix: self.prefix.clone(),
            object: self.object.clone(),
            items_decommissioned: self.items_decommissioned,
            items_decommission_failed: self.items_decommission_failed,
            bytes_done: self.bytes_done,
            bytes_failed: self.bytes_failed,
        }
    }

    // bucketPop should be called when a bucket is done decommissioning.
    // Adds the bucket to the list of decommissioned buckets and updates resume numbers.
    pub fn bucket_pop(&mut self, bucket: &str) -> bool {
        self.decommissioned_buckets.push(bucket.to_string());
        let Some(position) = self.queued_buckets.iter().position(|queued| queued == bucket) else {
            return false;
        };
        // Bucket is done.
        self.queued_buckets.remove(position);
        // Clear tracker info.
        if self.bucket == bucket {
            self.bucket = "".to_string(); // empty this out for next bucket
            self.prefix = "".to_string(); // empty this out for the next bucket
            self.object = "".to_string(); // empty this out for next object
        }
        true
    }

    pub fn is_bucket_decommissioned(&self, bucket: &str) -> bool {
        self.decommissioned_buckets.iter().any(|decommissioned| decommissioned == bucket)
    }

    pub fn bucket_push(&mut self, bucket: &DecomBucketInfo) {
        let wanted = bucket.string();
        if self.queued_buckets.iter().any(|queued| self.is_bucket_decommissioned(queued) || *queued == wanted) {
            return;
        }
        self.queued_buckets.push(wanted);
        self.bucket = bucket.name.clone();
        self.prefix = bucket.prefix.clone();
    }
}

/// Counts the volumes of one disk into `heal_buckets`; returns the listing error of the disk.
async fn count_volumes_of_disk(ctx: &Ctx, disk: Option<&Arc<dyn StorageAPI>>, heal_buckets: &dashmap::DashMap<String, VolInfo>, sys_dirs: &SysDirs) -> Option<Error> {
    let disk = disk?;
    let vols_info = match disk.list_vols(ctx).await {
        Ok(vols_info) => vols_info,
        Err(err) => return Some(err),
    };

    // StorageAPI can send volume names which are incompatible with buckets - these are skipped, like the meta-bucket.
    for vol_info in vols_info.iter().filter(|vol_info| !is_reserved_or_invalid_bucket(&vol_info.name, false, sys_dirs)) {
        heal_buckets
            .entry(vol_info.name.clone())
            .and_modify(|known| known.count += 1)
            .or_insert_with(|| VolInfo { name: vol_info.name.clone(), created: vol_info.created.clone(), count: 1, ..Default::default() });
    }
    None
}

// Whether the lifecycle rules delete the latest version of a listed entry (a restored copy aside): such an entry is
// left out of a regular, unversioned listing. None when the entry cannot be decoded, which ends the whole trigger.
fn latest_is_expired(app: &'static AppState, ctx: &Ctx, options: &ListPathOptions, entry: &mut MetaCacheEntry, versioned: bool) -> Option<bool> {
    // skip latest object from listing only for regular
    // listObjects calls, versioned based listing cannot
    // filter out between versions 'obj' cannot be truncated
    // in such a manner, so look for skipping an object only
    // for regular ListObjects() call only.
    if options.versioned || options.v1 {
        return Some(false);
    }
    let file_info = entry.file_info(&options.bucket).ok()?;
    let object_info = file_info.to_object_info(&app.cfg, &options.bucket, &entry.name, versioned);
    let Some(lifecycle) = &options.lifecycle else { return Some(false) };
    let action = trigger_block_on(eval_action_from_lifecycle(ctx, (**lifecycle).clone(), options.retention.clone(), options.replication.config.as_ref(), object_info)).action;
    Some(action.delete() && !action.delete_restored())
}

// Queues a version the lifecycle rules delete for expiry; true when it must not be queued for replication (a
// restored copy still is).
fn queue_expiry(app: &'static AppState, ctx: &Ctx, options: &ListPathOptions, object_info: &ObjectInfo) -> bool {
    let Some(lifecycle) = &options.lifecycle else { return false };
    let event = trigger_block_on(eval_action_from_lifecycle(ctx, (**lifecycle).clone(), options.retention.clone(), options.replication.config.as_ref(), object_info.clone()));
    if !event.action.delete() {
        return false;
    }
    if let Some(expiry) = app.ilm.expiry_state.read().as_ref() {
        expiry.enqueue_by_days(object_info.clone(), event.clone(), LC_EVENT_SRC_S3_LIST_OBJECTS);
    }
    !event.action.delete_restored()
}

// triggerBlockOn drives an async call from the sync listing filter (the caller is a sync closure).
fn trigger_block_on<F: std::future::Future>(future: F) -> F::Output {
    s3lite_rt::block_on(future)
}

/// Online and offline drive counters per endpoint, built from a drive report.
struct DriveCounters {
    online: admin_types::BackendDisks,
    offline: admin_types::BackendDisks,
}

impl DriveCounters {
    fn new(disks_info: &[admin_types::Disk]) -> Self {
        let mut counters = Self { online: admin_types::BackendDisks::default(), offline: admin_types::BackendDisks::default() };
        for disk in disks_info {
            counters.offline.entry(disk.endpoint.clone()).or_insert(0);
            counters.online.entry(disk.endpoint.clone()).or_insert(0);
        }
        counters
    }

    fn record(&mut self, disk: &admin_types::Disk) {
        let is_usable = disk.state == admin_types::DRIVE_STATE_OK || disk.state == admin_types::DRIVE_STATE_UNFORMATTED;
        let counter = if is_usable { &mut self.online } else { &mut self.offline };
        *counter.get_mut(&disk.endpoint).unwrap() += 1;
    }

    /// The root disks count as offline.
    fn reclassify_root_disks(&mut self, disks_info: &[admin_types::Disk]) {
        for disk in disks_info.iter().filter(|disk| disk.root_disk) {
            *self.offline.get_mut(&disk.endpoint).unwrap() += 1;
            *self.online.get_mut(&disk.endpoint).unwrap() -= 1;
        }
    }
}

// list all errors that can be ignored in a bucket metadata operation.
pub static BUCKET_METADATA_OP_IGNORED_ERRS: LazyLock<Vec<StorageError>> = LazyLock::new(|| {
    let mut errors: Vec<StorageError> = BUCKET_OP_IGNORED_ERRS.clone();
    errors.push(StorageError::VolumeNotFound);
    errors
});


//msgp:ignore decomBucketInfo
#[derive(Clone, Debug, Default)]
pub struct DecomBucketInfo {
    pub name: String,
    pub prefix: String,
}

impl DecomBucketInfo {
    pub fn string(&self) -> String {
        path_join(&[&self.name, &self.prefix])
    }
}

impl std::fmt::Display for DecomBucketInfo {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.string())
    }
}

impl PoolDecommissionInfo {
    /// MarshalMsg implements msgp.Marshaler
    pub fn marshal_msg(&self, bytes: Vec<u8>) -> Result<Vec<u8>> {
        let mut output = msgp::append_map_header(bytes, 16);
        output = self.encode_fields_1(output)?;
        output = self.encode_fields_2(output)?;
        Ok(output)
    }

    fn encode_fields_1(&self, mut output: Vec<u8>) -> Result<Vec<u8>> {
        output = msgp::append_string(output, "st");
        output = msgp::append_go_time(output, self.start_time.clone());
        output = msgp::append_string(output, "ss");
        output = msgp::append_int64(output, self.start_size as i64);
        output = msgp::append_string(output, "ts");
        output = msgp::append_int64(output, self.total_size as i64);
        output = msgp::append_string(output, "cs");
        output = msgp::append_int64(output, self.current_size as i64);
        output = msgp::append_string(output, "cmp");
        output = msgp::append_bool(output, self.complete);
        output = msgp::append_string(output, "fl");
        output = msgp::append_bool(output, self.failed);
        output = msgp::append_string(output, "cnl");
        output = msgp::append_bool(output, self.canceled);
        output = msgp::append_string(output, "bkts");
        output = msgp::append_array_with(output, self.queued_buckets.iter(), |output, item| msgp::append_string(output, item));
        output = msgp::append_string(output, "dbkts");
        output = msgp::append_array_with(output, self.decommissioned_buckets.iter(), |output, item| msgp::append_string(output, item));
        output = msgp::append_string(output, "bkt");
        output = msgp::append_string(output, &self.bucket);
        output = msgp::append_string(output, "pfx");
        output = msgp::append_string(output, &self.prefix);
        Ok(output)
    }

    fn encode_fields_2(&self, mut output: Vec<u8>) -> Result<Vec<u8>> {
        output = msgp::append_string(output, "obj");
        output = msgp::append_string(output, &self.object);
        output = msgp::append_string(output, "id");
        output = msgp::append_int64(output, self.items_decommissioned as i64);
        output = msgp::append_string(output, "idf");
        output = msgp::append_int64(output, self.items_decommission_failed as i64);
        output = msgp::append_string(output, "bd");
        output = msgp::append_int64(output, self.bytes_done as i64);
        output = msgp::append_string(output, "bf");
        output = msgp::append_int64(output, self.bytes_failed as i64);
        Ok(output)
    }

    /// UnmarshalMsg implements msgp.Unmarshaler
    pub fn unmarshal_msg<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::read_map_fields(self, bytes, POOL_DECOMMISSION_INFO_FIELDS)
    }

    fn decode_field_start_time<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.start_time, msgp::read_go_time_bytes), &["StartTime"])
    }

    fn decode_field_start_size<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.start_size, msgp::read_int64_bytes), &["StartSize"])
    }

    fn decode_field_total_size<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.total_size, msgp::read_int64_bytes), &["TotalSize"])
    }

    fn decode_field_current_size<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.current_size, msgp::read_int64_bytes), &["CurrentSize"])
    }

    fn decode_field_complete<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.complete, msgp::read_bool_bytes), &["Complete"])
    }

    fn decode_field_failed<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.failed, msgp::read_bool_bytes), &["Failed"])
    }

    fn decode_field_canceled<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.canceled, msgp::read_bool_bytes), &["Canceled"])
    }

    fn decode_field_queued_buckets<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_array_into(bytes, &mut self.queued_buckets, |bytes, slot| msgp::read_value_into(bytes, slot, msgp::read_string_bytes)), &["QueuedBuckets"])
    }

    fn decode_field_decommissioned_buckets<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_array_into(bytes, &mut self.decommissioned_buckets, |bytes, slot| msgp::read_value_into(bytes, slot, msgp::read_string_bytes)), &["DecommissionedBuckets"])
    }

    fn decode_field_bucket<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.bucket, msgp::read_string_bytes), &["Bucket"])
    }

    fn decode_field_prefix<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.prefix, msgp::read_string_bytes), &["Prefix"])
    }

    fn decode_field_object<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.object, msgp::read_string_bytes), &["Object"])
    }

    fn decode_field_items_decommissioned<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.items_decommissioned, msgp::read_int64_bytes), &["ItemsDecommissioned"])
    }

    fn decode_field_items_decommission_failed<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.items_decommission_failed, msgp::read_int64_bytes), &["ItemsDecommissionFailed"])
    }

    fn decode_field_bytes_done<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.bytes_done, msgp::read_int64_bytes), &["BytesDone"])
    }

    fn decode_field_bytes_failed<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.bytes_failed, msgp::read_int64_bytes), &["BytesFailed"])
    }
}

impl PoolStatus {
    /// MarshalMsg implements msgp.Marshaler
    pub fn marshal_msg(&self, bytes: Vec<u8>) -> Result<Vec<u8>> {
        let mut output = msgp::append_map_header(bytes, 4);
        output = msgp::append_string(output, "id");
        output = msgp::append_int(output, self.id as i64);
        output = msgp::append_string(output, "cl");
        output = msgp::append_string(output, &self.cmd_line);
        output = msgp::append_string(output, "lu");
        output = msgp::append_go_time(output, self.last_update.clone());
        output = msgp::append_string(output, "dec");
        output = msgp::append_option_of(output, self.decommission.as_ref(), |output, value| value.marshal_msg(output))?;
        Ok(output)
    }

    /// UnmarshalMsg implements msgp.Unmarshaler
    pub fn unmarshal_msg<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::read_map_fields(self, bytes, POOL_STATUS_FIELDS)
    }

    fn decode_field_id<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.id, msgp::read_int_bytes), &["ID"])
    }

    fn decode_field_cmd_line<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.cmd_line, msgp::read_string_bytes), &["CmdLine"])
    }

    fn decode_field_last_update<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.last_update, msgp::read_go_time_bytes), &["LastUpdate"])
    }

    fn decode_field_decommission<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_option_into(bytes, &mut self.decommission, |bytes, slot| slot.unmarshal_msg(bytes)), &["Decommission"])
    }
}

impl RebalStatus {
    pub fn marshal_msg(&self, bytes: Vec<u8>) -> Result<Vec<u8>> {
        let output = bytes;
        Ok(msgp::append_uint8(output, self.0 as u8))
    }

    pub fn unmarshal_msg<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.0, msgp::read_uint8_bytes), &["rebalStatus"])
    }
}

const POOL_DECOMMISSION_INFO_FIELDS: &[msgp::FieldDecoder<PoolDecommissionInfo>] = &[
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

const POOL_STATUS_FIELDS: &[msgp::FieldDecoder<PoolStatus>] = &[
    msgp::FieldDecoder { name: "id", bit: 0, decode: PoolStatus::decode_field_id },
    msgp::FieldDecoder { name: "cl", bit: 0, decode: PoolStatus::decode_field_cmd_line },
    msgp::FieldDecoder { name: "lu", bit: 0, decode: PoolStatus::decode_field_last_update },
    msgp::FieldDecoder { name: "dec", bit: 0, decode: PoolStatus::decode_field_decommission },
];

impl RebalSaveOpts {
    pub fn marshal_msg(&self, bytes: Vec<u8>) -> Result<Vec<u8>> {
        let output = bytes;
        Ok(msgp::append_uint8(output, self.0 as u8))
    }

    pub fn unmarshal_msg<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.0, msgp::read_uint8_bytes), &["rebalSaveOpts"])
    }
}

pub fn with_replication_trust(ctx: &Ctx, trusted: bool, replica_trusted: bool) -> Ctx {
    let ctx = ctx.with_value(ReplicationTrust(trusted));
    ctx.with_value(ReplicaTrust(trusted && replica_trusted))
}
