//! PORT OF go-src/cmd/object-api-interface.go (397 lines)
#![warn(unused_must_use)]
use s3lite_time::Timestamp;
use s3lite_types::reloc::replication::REPLICATION_STATUS;
use s3lite_types::reloc::reserved::RESERVED_METADATA_PREFIX_LOWER;
use crate::cmd::engine_vocab::{
    DeleteAllMatch, DeleteAllResult, ObjectLockState, ObjectMetaEncryptFn, ReplicaContentGuardFn,
    RestoreOwner, RestoreRequestStatus, SRBucketDeleteOp,
};
use crate::ports::storage::StorageAPI;
use s3lite_kernel::domain::kernel::miscutil::{ItemOrErr, utc_now};
use s3lite_types::cmd::{
    BucketInfo, CompletePart, FileInfo, HTTPRangeSpec, HTTPRangeSpecMethods, ListMultipartsInfo,
    ListObjectVersionsInfo, ListObjectsInfo, ListObjectsV2Info, ListPartsInfo, MultipartInfo,
    NewMultipartUploadResult, ObjectInfo, PartInfo, StorageInfo,
};
use s3lite_types::cmd::data_usage_utils::DataUsageInfo;
use s3lite_types::cmd::restore_attempt::RestoreAttempt;
use s3lite_types::reloc::erasure::{CopyObjectPlan, HealObjectFn, HealthOptions, HealthResult, ObjectLockRequest};
use s3lite_types::reloc::ilm::{LcAuditEvent, RestoreObjectRequest};
use s3lite_types::reloc::locking::LockContext;
use s3lite_types::reloc::readers::{GetObjectReader, PutObjReader};
use s3lite_types::reloc::replication::{
    ReplicateDecision, ReplicationState, VersionPurgeStatusType, replication_statuses_map,
    version_purge_statuses_map,
};
use s3lite_types::reloc::usage::{DeletedObject, ObjectToDelete};
use base64::Engine as _;
use s3lite_crypto::internal::crypto::Type as _;
use s3lite_hash::internal::hash::ReaderPtr as _;
use s3lite_logger::internal::logger::ReqInfoPtr as _;
use s3lite_logger::internal::store::Store as _;
use crate::prelude::{Error, Result};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use async_trait::async_trait;
use futures::future::BoxFuture;
use crate::internal::bucket::replication;
use crate::internal::hash;
use crate::admin_types;
use crate::s3_client::pkg::encrypt;
use crate::s3_client::pkg::tags;
use s3lite_ctx::Ctx;
use crate::ports::locking::RWLocker;

// msgp:ignore ObjectOptions TransitionOptions DeleteBucketOptions

// CheckPreconditionFn resolves to true if precondition check failed. It is async because evaluating a
// precondition may need to await IAM/KMS lookups (authorization, ETag decryption).
pub type CheckPreconditionFn = Arc<dyn Fn(ObjectInfo) -> BoxFuture<'static, bool> + Send + Sync>;

// EvalMetadataFn validates input objInfo and GetObjectInfo error and returns an updated metadata and replication decision if any.
// It is async (replication / retention evaluation awaits); the ObjectInfo is passed by value and handed back updated.
pub type EvalMetadataFn = Arc<dyn Fn(ObjectInfo, Option<Error>) -> BoxFuture<'static, (ObjectInfo, ReplicateDecision, Option<Error>)> + Send + Sync>;

// evalMetadataFnSync adapts a purely synchronous metadata evaluation (no awaits needed) to an EvalMetadataFn.
pub fn eval_metadata_fn_sync<F>(f: F) -> EvalMetadataFn
where
    F: Fn(&mut ObjectInfo, Option<Error>) -> (ReplicateDecision, Option<Error>) + Send + Sync + 'static,
{
    let f = Arc::new(f);
    Arc::new(move |mut oi: ObjectInfo, err: Option<Error>| -> BoxFuture<'static, (ObjectInfo, ReplicateDecision, Option<Error>)> {
        let f = f.clone();
        Box::pin(async move {
            let (dsc, new_error) = f(&mut oi, err);
            (oi, dsc, new_error)
        })
    })
}

// EvalRetentionBypassFn validates input objInfo and GetObjectInfo error and returns an error if retention bypass is not allowed.
pub type EvalRetentionBypassFn = Arc<dyn Fn(ObjectInfo, Option<Error>) -> BoxFuture<'static, Result<()>> + Send + Sync>;

// GetObjectInfoFn is the signature of GetObjectInfo function.
pub type GetObjectInfoFn = Arc<dyn Fn(Ctx, String, String, ObjectOptions) -> BoxFuture<'static, Result<ObjectInfo>> + Send + Sync>;

// WalkVersionsSortOrder represents the sort order in which versions of an
// object should be returned by ObjectLayer.Walk method
pub(crate) type WalkVersionsSortOrder = u8;

// WalkVersionsSortAsc - Sort in ascending order of ModTime
pub const WALK_VERSIONS_SORT_ASC: WalkVersionsSortOrder = 0;
// WalkVersionsSortDesc - Sort in descending order of ModTime
pub const WALK_VERSIONS_SORT_DESC: WalkVersionsSortOrder = 1;

// ObjectOptions represents object options for ObjectLayer object operations
#[derive(Clone, Default)]
pub struct ObjectOptions {
    pub server_side_encryption: Option<encrypt::ServerSide>,
    pub version_suspended: bool, // indicates if the bucket was previously versioned but is currently suspended.
    pub versioned: bool,        // indicates if the bucket is versioned
    pub version_id: String,      // Specifies the versionID which needs to be overwritten or read
    pub m_time: Timestamp,   // Is only set in POST/PUT operations
    pub expires: Timestamp, // Is only used in POST/PUT operations

    pub delete_marker: bool,            // Is only set in DELETE operations for delete marker replication
    pub check_dm_replication_ready: bool, // Is delete marker ready to be replicated - set only during HEAD
    pub tagging: bool,                 // Is only in GET/HEAD operations to return tagging metadata along with regular metadata and body.
    pub tagging_count: bool,            // GET/HEAD caller is authorized to receive object tag metadata.

    pub user_defined: HashMap<String, String>,        // only set in case of POST/PUT operations
    pub object_attributes: HashSet<String>,           // Attribute tags defined by the users for the GetObjectAttributes request
    pub max_parts: i32,                               // used in GetObjectAttributes. Signals how many parts we should return
    pub part_number_marker: i32,                       // used in GetObjectAttributes. Signals the part number after which results should be returned
    pub part_number: i32,                             // only useful in case of GetObject/HeadObject
    pub check_precond_fn: Option<CheckPreconditionFn>, // only set during GetObject/HeadObject/CopyObjectPart preconditional valuation
    pub eval_metadata_fn: Option<EvalMetadataFn>,      // only set for retention settings, meant to be used only when updating metadata in-place.
    pub delete_replication: ReplicationState,         // Represents internal replication state needed for Delete replication
    pub transition: TransitionOptions,
    pub expiration: ExpirationOptions,
    pub lifecycle_audit_event: LcAuditEvent,

    pub want_checksum: Option<hash::Checksum>, // x-amz-checksum-XXX checksum sent to PutObject/ CompleteMultipartUpload.
    pub want_checksum_type: String,             // explicit x-amz-checksum-type value on CompleteMultipartUpload.

    pub want_server_side_checksum_type: hash::ChecksumType, // if set, we compute a server-side checksum of this type

    pub no_decryption: bool,                                 // indicates if the stream must be decrypted.
    pub preserve_e_tag: String,                               // preserves this etag during a PUT call.
    pub no_lock: bool,                                       // indicates to lower layers if the caller is expecting to hold locks.
    pub has_if_match: bool,                                   // indicates if the request has If-Match header
    pub proxy_request: bool,                                 // only set for GET/HEAD in active-active replication scenario
    pub proxy_header_set: bool,                               // only set for GET/HEAD in active-active replication scenario
    pub replication_request: bool,                           // true only if replication request
    pub replication_source_tagging_timestamp: Timestamp,   // set if SrvSourceTaggingTimestamp received
    pub replication_source_legalhold_timestamp: Timestamp, // set if SrvSourceObjectLegalholdTimestamp received
    pub replication_source_retention_timestamp: Timestamp, // set if SrvSourceObjectRetentionTimestamp received
    pub replica_lock_reconcile: bool,                         // re-order a trusted replica write against the destination version under the object write lock
    pub delete_prefix: bool,                                 // set true to enforce a prefix deletion, only application for DeleteObject API,
    pub delete_prefix_object: bool,                           // set true when object's erasure set is resolvable by object name (using getHashedSetIndex)

    // DeleteAllVersions asks DeleteObject to purge every version of exactly
    // this key by version ID, for an ILM or batch expiry of all versions;
    // see erasureServerPools.deleteAllVersions. In memory only.
    pub delete_all_versions: bool,
    // DeleteAllLatest is the latest version that a batch expiry matched.
    // The purge of all versions only runs while it is still the latest.
    pub delete_all_latest: Option<Arc<DeleteAllMatch>>,
    // DeleteAllResult, when set, receives what a purge of all versions
    // confirmed, also when it fails part way.
    pub delete_all_result: Option<Arc<parking_lot::Mutex<DeleteAllResult>>>,
    // deleteAllAuthorize authorizes a batch purge of all versions, which
    // needs it, on every copy of every version the purge approved and every
    // revision of one that a drive holds, one of each distinct version ID
    // and tags, before it deletes any; its error refuses the key and is
    // returned. Set by batch expiration only, never from a request.
    pub delete_all_authorize: Option<Arc<dyn Fn(Vec<ObjectInfo>) -> futures::future::BoxFuture<'static, Result<()>> + Send + Sync>>,

    // Pools-layer version resolver; the caller holds the shared object lock.
    pub replica_object_info: Option<GetObjectInfoFn>,
    // Verifies protected content in every pool before a replica commits.
    pub replica_content_guard: Option<ReplicaContentGuardFn>,
    // Selected under the object locks, before copy encryption/compression.
    pub copy_plan: Option<Arc<CopyObjectPlan>>,

    // RefuseLockedOverwrite refuses, under the destination's write lock, a
    // write that would replace a stored version Object Lock protects: the
    // version it writes, or the version a delete marker it writes names.
    // It returns ObjectLocked. Set by batch replication pulls.
    pub refuse_locked_overwrite: bool,

    pub speedtest: bool, // object call specifically meant for SpeedTest code, set to 'true' when invoked by SpeedtestHandler.

    // Use the maximum parity (N/2), used when saving server configuration files
    pub max_parity: bool,

    // Provides a per object encryption function, allowing metadata encryption.
    pub encrypt_fn: Option<ObjectMetaEncryptFn>,

    // SkipDecommissioned set to 'true' if the call requires skipping the pool being decommissioned.
    // mainly set for certain WRITE operations.
    pub skip_decommissioned: bool,
    // SkipRebalancing should be set to 'true' if the call should skip pools
    // participating in a rebalance operation. Typically set for 'write' operations.
    pub skip_rebalancing: bool,

    pub src_pool_idx: i32, // set by PutObject/CompleteMultipart operations due to rebalance; used to prevent rebalance src, dst pools to be the same

    pub data_movement: bool, // indicates an going decommisionning or rebalacing

    pub prefix_enabled_fn: Option<Arc<dyn Fn(&str) -> bool + Send + Sync>>, // function which returns true if versioning is enabled on prefix

    // IndexCB will return any index created but the compression.
    // Object must have been read at this point.
    pub index_cb: Option<Arc<dyn Fn() -> Vec<u8> + Send + Sync>>,

    // InclFreeVersions indicates that free versions need to be included
    // when looking up a version by fi.VersionID
    pub incl_free_versions: bool,
    // SkipFreeVersion skips adding a free version when a tiered version is
    // being replaced. Used when expiring tiered content or retiring a copy
    // whose tier reference is still owned by another copy.
    pub skip_free_version: bool,

    pub metadata_chg: bool,                                   // is true if it is a metadata update operation.
    pub eval_retention_bypass_fn: Option<EvalRetentionBypassFn>, // only set for enforcing retention bypass on DeleteObject.

    pub fast_get_obj_info: bool, // Only for S3 Head/Get Object calls for now
    pub no_audit_log: bool,     // Only set for decom, rebalance, to avoid double audits.
}

// WalkOptions provides filtering, marker and other Walk() specific options.
#[derive(Clone, Default, Serialize, Deserialize)]
pub struct WalkOptions {
    #[serde(skip)]
    pub filter: Option<Arc<dyn Fn(FileInfo) -> bool + Send + Sync>>, // return WalkFilter returns 'true/false'
    #[serde(rename = "Marker")]
    pub marker: String,                                              // set to skip until this object
    #[serde(rename = "LatestOnly")]
    pub latest_only: bool,                                            // returns only latest versions for all matching objects
    #[serde(rename = "AskDisks")]
    pub ask_disks: String,                                            // dictates how many disks are being listed
    #[serde(rename = "VersionsSort")]
    pub versions_sort: WalkVersionsSortOrder,                         // sort order for versions of the same object; default: Ascending order in ModTime
    #[serde(rename = "Limit")]
    pub limit: i32,                                                  // maximum number of items, 0 means no limit
}

// ExpirationOptions represents object options for object expiration at objectLayer.
#[derive(Clone, Default, Serialize, Deserialize)]
pub struct ExpirationOptions {
    #[serde(rename = "Expire")]
    pub expire: bool,
    // CheckedAllPools: the expiry was checked with the versions of the
    // object in all pools (checkExpiryAllPools). A set does not check it
    // again with the versions it holds alone.
    #[serde(rename = "CheckedAllPools")]
    pub checked_all_pools: bool,
    // ApprovedProtection: the Object Lock state of the version with which
    // the check approved its expiry. The set compares it with the state it
    // reads (checkedExpiryRefused). In memory only.
    #[serde(skip)]
    pub approved_protection: ObjectLockState,
}

// TransitionOptions represents object options for transition ObjectLayer operation
#[derive(Clone, Default)]
pub struct TransitionOptions {
    pub status: String,
    pub tier: String,
    pub e_tag: String,
    pub restore_request: Option<Arc<RestoreObjectRequest>>,
    pub restore_expiry: Timestamp,
    pub expire_restored: bool,

    // attempt is the native restore a call belongs to: the attempt that
    // POST marked on the version, see restoreRequest.
    pub attempt: Option<Arc<RestoreAttempt>>,
    // owner is the restore lock of the version, which POST hands to the
    // worker that runs attempt, see erasureServerPools.RestoreTransitionedObject.
    pub owner: Option<Arc<RestoreOwner>>,
    // restoreDate is the request date POST recorded with attempt.
    pub restore_date: String,
}

// MakeBucketOptions represents bucket options for ObjectLayer bucket operations
#[derive(Clone, Default, Serialize, Deserialize)]
pub struct MakeBucketOptions {
    #[serde(rename = "LockEnabled")]
    pub lock_enabled: bool,
    #[serde(rename = "VersioningEnabled")]
    pub versioning_enabled: bool,
    #[serde(rename = "ForceCreate")]
    pub force_create: bool,          // Create buckets even if they are already created.
    #[serde(rename = "CreatedAt")]
    pub created_at: Timestamp,   // only for site replication
    #[serde(rename = "NoLock")]
    pub no_lock: bool,               // does not lock the make bucket call if set to 'true'
}

// DeleteBucketOptions provides options for DeleteBucket calls.
#[derive(Clone, Default)]
pub struct DeleteBucketOptions {
    pub no_lock: bool,              // does not lock the delete bucket call if set to 'true'
    pub no_recreate: bool,          // do not recreate bucket on delete failures
    pub force: bool,               // Force deletion
    pub sr_delete_op: SRBucketDeleteOp, // only when site replication is enabled
}

// BucketOptions (options of ListBuckets / GetBucketInfo) moved to s3lite-types: it is a payload of the peer S3
// calls and the grid transport (rank R6) must name it without depending on this crate.
pub use s3lite_types::cmd::bucket_options::BucketOptions;

impl ObjectOptions {
    // SetReplicaStatus sets replica status and timestamp for delete operations in ObjectOptions
    pub fn set_replica_status(&mut self, state: replication::StatusType) {
        let object_options = self;
        object_options.delete_replication.replica_status = state;
        object_options.delete_replication.replica_time_stamp = utc_now();
    }

    // DeleteMarkerReplicationStatus - returns replication status of delete marker from DeleteReplication state in ObjectOptions
    pub fn delete_marker_replication_status(&self) -> replication::StatusType {
        let object_options = self;
        object_options.delete_replication.composite_replication_status()
    }

    // VersionPurgeStatus - returns version purge status from DeleteReplication state in ObjectOptions
    pub fn version_purge_status(&self) -> VersionPurgeStatusType {
        let object_options = self;
        object_options.delete_replication.composite_version_purge_status()
    }

    // SetDeleteReplicationState sets the delete replication options.
    pub fn set_delete_replication_state(&mut self, dsc: ReplicateDecision, _v_id: &str) {
        let object_options = self;
        object_options.delete_replication = ReplicationState {
            replicate_decision_str: dsc.string(),
            ..Default::default()
        };
        match object_options.version_id.as_str() {
            "" => {
                object_options.delete_replication.replication_status_internal = dsc.pending_status();
                object_options.delete_replication.targets = replication_statuses_map(&object_options.delete_replication.replication_status_internal);
            }
            _ => {
                object_options.delete_replication.version_purge_status_internal = dsc.pending_status();
                object_options.delete_replication.purge_targets = version_purge_statuses_map(&object_options.delete_replication.version_purge_status_internal);
            }
        }
    }

    // PutReplicationState gets ReplicationState for PUT operation from ObjectOptions
    pub fn put_replication_state(&self) -> ReplicationState {
        let object_options = self;
        let mut replication_state = ReplicationState::default();
        let Some(rstatus) = object_options.user_defined.get(&format!("{RESERVED_METADATA_PREFIX_LOWER}{REPLICATION_STATUS}")) else {
            return replication_state;
        };
        replication_state.replication_status_internal = rstatus.clone();
        replication_state.targets = replication_statuses_map(rstatus);
        replication_state
    }

    // SetEvalMetadataFn sets the metadata evaluation function
    pub fn set_eval_metadata_fn(&mut self, f: EvalMetadataFn) {
        let object_options = self;
        object_options.eval_metadata_fn = Some(f);
    }

    // SetEvalRetentionBypassFn sets the retention bypass function
    pub fn set_eval_retention_bypass_fn(&mut self, f: EvalRetentionBypassFn) {
        let object_options = self;
        object_options.eval_retention_bypass_fn = Some(f);
    }
}

pub use crate::ports::object::{
    BucketPrefix, CopyPartSpec, CopySpec, ListObjectsArgs, ListObjectsV2Args, ListUploadsArgs, ListVersionsArgs, ObjectLayer, ObjectRef,
    PartRef, PartsPage, ReadRequest, UploadRef,
};

// GetObject - TODO(aead): This function just acts as an adapter for GetObject tests and benchmarks
// since the GetObject method of the ObjectLayer interface has been removed. Once, the
// tests are adjusted to use GetObjectNInfo this function can be removed.
/// GetObjectTarget names the object GetObject reads: the byte range `[startOffset, startOffset + length)` and the
/// ETag the read is conditional on (empty: unconditional).
pub struct GetObjectTarget<'a> {
    pub bucket: &'a str,
    pub object: &'a str,
    pub start_offset: i64,
    pub length: i64,
    pub etag: &'a str,
}

pub async fn get_object(ctx: &Ctx, api: &dyn ObjectLayer, target: GetObjectTarget<'_>, writer: &mut (dyn tokio::io::AsyncWrite + Unpin + Send), options: ObjectOptions) -> Result<()> {
    let GetObjectTarget { bucket, object, start_offset, length, etag } = target;
    let mut header = ::http::HeaderMap::new();
    if !etag.is_empty()
        && let Ok(header_value) = ::http::HeaderValue::from_str(etag)
    {
        header.insert(::http::header::ETAG, header_value);
    }
    let range = Some(HTTPRangeSpec { start: start_offset, end: start_offset + length, ..Default::default() });

    let mut reader = api.get_object_n_info(ctx, ObjectRef::new(bucket, object), ReadRequest { rs: range, headers: header }, options).await?;
    // defer reader.Close()
    let mut buffer = vec![0u8; 32 * 1024];
    let res: Result<()> = loop {
        match tokio::io::AsyncReadExt::read(&mut reader, &mut buffer).await {
            Ok(0) => break Ok(()),
            Ok(n) => {
                if let Err(error) = tokio::io::AsyncWriteExt::write_all(&mut *writer, &buffer[..n]).await {
                    break Err(error.into());
                }
            }
            Err(error) => break Err(error.into()),
        }
    };
    let _ = reader.close();
    res
}

// Forwarding impls so Arc<dyn ObjectLayer> / &dyn ObjectLayer coerce to &dyn ObjectLayer (Go: interface values).
#[async_trait]
impl<T: ObjectLayer + ?Sized> ObjectLayer for Arc<T> {
    fn as_any(&self) -> &dyn std::any::Any {
        (**self).as_any()
    }
    fn sys_dirs(&self) -> &s3lite_kernel::domain::kernel::sysdirs::SysDirs {
        (**self).sys_dirs()
    }
    fn new_ns_lock(&self, bucket: &str, objects: &[&str]) -> Arc<dyn RWLocker> {
        (**self).new_ns_lock(bucket, objects)
    }
    fn new_object_ns_lock(&self, bucket: &str, object: &str) -> Arc<dyn RWLocker> {
        (**self).new_object_ns_lock(bucket, object)
    }
    async fn lock_objects(&self, ctx: &Ctx, reqs: &[ObjectLockRequest]) -> Result<(LockContext, Box<dyn FnOnce() + Send>)> {
        (**self).lock_objects(ctx, reqs).await
    }
    async fn prepare_copy_object(&self, ctx: &Ctx, spec: CopySpec<'_>) -> Result<CopyObjectPlan> {
        (**self).prepare_copy_object(ctx, spec).await
    }
    async fn shutdown(&self, ctx: &Ctx) -> Result<()> {
        (**self).shutdown(ctx).await
    }
    async fn ns_scanner(&self, ctx: &Ctx, updates: tokio::sync::mpsc::Sender<DataUsageInfo>, want_cycle: u32, scan_mode: admin_types::HealScanMode) -> Result<()> {
        (**self).ns_scanner(ctx, updates, want_cycle, scan_mode).await
    }
    fn backend_info(&self) -> admin_types::BackendInfo {
        (**self).backend_info()
    }
    fn legacy(&self) -> bool {
        (**self).legacy()
    }
    async fn storage_info(&self, ctx: &Ctx, metrics: bool) -> StorageInfo {
        (**self).storage_info(ctx, metrics).await
    }
    async fn local_storage_info(&self, ctx: &Ctx, metrics: bool) -> StorageInfo {
        (**self).local_storage_info(ctx, metrics).await
    }
    async fn make_bucket(&self, ctx: &Ctx, bucket: &str, options: MakeBucketOptions) -> Result<()> {
        (**self).make_bucket(ctx, bucket, options).await
    }
    async fn get_bucket_info(&self, ctx: &Ctx, bucket: &str, options: BucketOptions) -> Result<BucketInfo> {
        (**self).get_bucket_info(ctx, bucket, options).await
    }
    async fn list_buckets(&self, ctx: &Ctx, options: BucketOptions) -> Result<Vec<BucketInfo>> {
        (**self).list_buckets(ctx, options).await
    }
    async fn delete_bucket(&self, ctx: &Ctx, bucket: &str, options: DeleteBucketOptions) -> Result<()> {
        (**self).delete_bucket(ctx, bucket, options).await
    }
    async fn list_objects(&self, ctx: &Ctx, args: ListObjectsArgs<'_>) -> Result<ListObjectsInfo> {
        (**self).list_objects(ctx, args).await
    }
    async fn list_objects_v2(&self, ctx: &Ctx, args: ListObjectsV2Args<'_>) -> Result<ListObjectsV2Info> {
        (**self).list_objects_v2(ctx, args).await
    }
    async fn list_object_versions(&self, ctx: &Ctx, args: ListVersionsArgs<'_>) -> Result<ListObjectVersionsInfo> {
        (**self).list_object_versions(ctx, args).await
    }
    async fn walk(&self, ctx: &Ctx, scope: BucketPrefix<'_>, results: tokio::sync::mpsc::Sender<ItemOrErr<ObjectInfo>>, options: WalkOptions) -> Result<()> {
        (**self).walk(ctx, scope, results, options).await
    }
    async fn get_object_n_info(&self, ctx: &Ctx, object: ObjectRef<'_>, request: ReadRequest, options: ObjectOptions) -> Result<GetObjectReader> {
        (**self).get_object_n_info(ctx, object, request, options).await
    }
    async fn get_object_info(&self, ctx: &Ctx, bucket: &str, object: &str, options: ObjectOptions) -> Result<ObjectInfo> {
        (**self).get_object_info(ctx, bucket, object, options).await
    }
    async fn put_object(&self, ctx: &Ctx, object: ObjectRef<'_>, data: PutObjReader, options: ObjectOptions) -> Result<ObjectInfo> {
        (**self).put_object(ctx, object, data, options).await
    }
    async fn copy_object(&self, ctx: &Ctx, spec: CopySpec<'_>) -> Result<ObjectInfo> {
        (**self).copy_object(ctx, spec).await
    }
    async fn delete_object(&self, ctx: &Ctx, bucket: &str, object: &str, options: ObjectOptions) -> Result<ObjectInfo> {
        (**self).delete_object(ctx, bucket, object, options).await
    }
    async fn delete_objects(&self, ctx: &Ctx, bucket: &str, objects: Vec<ObjectToDelete>, options: ObjectOptions) -> (Vec<DeletedObject>, Vec<Option<Error>>) {
        (**self).delete_objects(ctx, bucket, objects, options).await
    }
    async fn transition_object(&self, ctx: &Ctx, bucket: &str, object: &str, options: ObjectOptions) -> Result<()> {
        (**self).transition_object(ctx, bucket, object, options).await
    }
    async fn restore_transitioned_object(&self, ctx: &Ctx, bucket: &str, object: &str, options: ObjectOptions) -> Result<()> {
        (**self).restore_transitioned_object(ctx, bucket, object, options).await
    }
    async fn restore_request(&self, ctx: &Ctx, object: ObjectRef<'_>, options: ObjectOptions, target: ObjectInfo) -> Result<RestoreRequestStatus> {
        (**self).restore_request(ctx, object, options, target).await
    }
    async fn list_multipart_uploads(&self, ctx: &Ctx, args: ListUploadsArgs<'_>) -> Result<ListMultipartsInfo> {
        (**self).list_multipart_uploads(ctx, args).await
    }
    async fn new_multipart_upload(&self, ctx: &Ctx, bucket: &str, object: &str, options: ObjectOptions) -> Result<NewMultipartUploadResult> {
        (**self).new_multipart_upload(ctx, bucket, object, options).await
    }
    async fn copy_object_part(&self, ctx: &Ctx, spec: CopyPartSpec<'_>) -> Result<PartInfo> {
        (**self).copy_object_part(ctx, spec).await
    }
    async fn put_object_part(&self, ctx: &Ctx, part: PartRef<'_>, data: PutObjReader, options: ObjectOptions) -> Result<PartInfo> {
        (**self).put_object_part(ctx, part, data, options).await
    }
    async fn get_multipart_info(&self, ctx: &Ctx, upload: UploadRef<'_>, options: ObjectOptions) -> Result<MultipartInfo> {
        (**self).get_multipart_info(ctx, upload, options).await
    }
    async fn list_object_parts(&self, ctx: &Ctx, upload: UploadRef<'_>, page: PartsPage, options: ObjectOptions) -> Result<ListPartsInfo> {
        (**self).list_object_parts(ctx, upload, page, options).await
    }
    async fn abort_multipart_upload(&self, ctx: &Ctx, upload: UploadRef<'_>, options: ObjectOptions) -> Result<()> {
        (**self).abort_multipart_upload(ctx, upload, options).await
    }
    async fn complete_multipart_upload(&self, ctx: &Ctx, upload: UploadRef<'_>, uploaded_parts: Vec<CompletePart>, options: ObjectOptions) -> Result<ObjectInfo> {
        (**self).complete_multipart_upload(ctx, upload, uploaded_parts, options).await
    }
    fn get_disks(&self, pool_idx: i32, set_idx: i32) -> Result<Vec<Arc<dyn StorageAPI>>> {
        (**self).get_disks(pool_idx, set_idx)
    }
    fn set_drive_counts(&self) -> Vec<i32> {
        (**self).set_drive_counts()
    }
    async fn heal_format(&self, ctx: &Ctx, dry_run: bool) -> Result<admin_types::HealResultItem> {
        (**self).heal_format(ctx, dry_run).await
    }
    async fn heal_bucket(&self, ctx: &Ctx, bucket: &str, options: admin_types::HealOpts) -> Result<admin_types::HealResultItem> {
        (**self).heal_bucket(ctx, bucket, options).await
    }
    async fn heal_object(&self, ctx: &Ctx, object: ObjectRef<'_>, version_id: &str, options: admin_types::HealOpts) -> (admin_types::HealResultItem, Option<Error>) {
        (**self).heal_object(ctx, object, version_id, options).await
    }
    async fn heal_objects(&self, ctx: &Ctx, scope: BucketPrefix<'_>, options: admin_types::HealOpts, f: HealObjectFn) -> Result<()> {
        (**self).heal_objects(ctx, scope, options, f).await
    }
    async fn check_abandoned_parts(&self, ctx: &Ctx, bucket: &str, object: &str, options: admin_types::HealOpts) -> Result<()> {
        (**self).check_abandoned_parts(ctx, bucket, object, options).await
    }
    async fn health(&self, ctx: &Ctx, options: HealthOptions) -> HealthResult {
        (**self).health(ctx, options).await
    }
    async fn put_object_metadata(&self, ctx: &Ctx, bucket: &str, object: &str, options: ObjectOptions) -> Result<ObjectInfo> {
        (**self).put_object_metadata(ctx, bucket, object, options).await
    }
    async fn decom_tiered_object(&self, ctx: &Ctx, object: ObjectRef<'_>, file_info: FileInfo, options: ObjectOptions) -> Result<()> {
        (**self).decom_tiered_object(ctx, object, file_info, options).await
    }
    async fn put_object_tags(&self, ctx: &Ctx, object: ObjectRef<'_>, tags: &str, options: ObjectOptions) -> Result<ObjectInfo> {
        (**self).put_object_tags(ctx, object, tags, options).await
    }
    async fn get_object_tags(&self, ctx: &Ctx, bucket: &str, object: &str, options: ObjectOptions) -> Result<Option<tags::Tags>> {
        (**self).get_object_tags(ctx, bucket, object, options).await
    }
    async fn delete_object_tags(&self, ctx: &Ctx, bucket: &str, object: &str, options: ObjectOptions) -> Result<ObjectInfo> {
        (**self).delete_object_tags(ctx, bucket, object, options).await
    }
}

#[async_trait]
impl<T: ObjectLayer + ?Sized> ObjectLayer for &T {
    fn as_any(&self) -> &dyn std::any::Any {
        (**self).as_any()
    }
    fn sys_dirs(&self) -> &s3lite_kernel::domain::kernel::sysdirs::SysDirs {
        (**self).sys_dirs()
    }
    fn new_ns_lock(&self, bucket: &str, objects: &[&str]) -> Arc<dyn RWLocker> {
        (**self).new_ns_lock(bucket, objects)
    }
    fn new_object_ns_lock(&self, bucket: &str, object: &str) -> Arc<dyn RWLocker> {
        (**self).new_object_ns_lock(bucket, object)
    }
    async fn lock_objects(&self, ctx: &Ctx, reqs: &[ObjectLockRequest]) -> Result<(LockContext, Box<dyn FnOnce() + Send>)> {
        (**self).lock_objects(ctx, reqs).await
    }
    async fn prepare_copy_object(&self, ctx: &Ctx, spec: CopySpec<'_>) -> Result<CopyObjectPlan> {
        (**self).prepare_copy_object(ctx, spec).await
    }
    async fn shutdown(&self, ctx: &Ctx) -> Result<()> {
        (**self).shutdown(ctx).await
    }
    async fn ns_scanner(&self, ctx: &Ctx, updates: tokio::sync::mpsc::Sender<DataUsageInfo>, want_cycle: u32, scan_mode: admin_types::HealScanMode) -> Result<()> {
        (**self).ns_scanner(ctx, updates, want_cycle, scan_mode).await
    }
    fn backend_info(&self) -> admin_types::BackendInfo {
        (**self).backend_info()
    }
    fn legacy(&self) -> bool {
        (**self).legacy()
    }
    async fn storage_info(&self, ctx: &Ctx, metrics: bool) -> StorageInfo {
        (**self).storage_info(ctx, metrics).await
    }
    async fn local_storage_info(&self, ctx: &Ctx, metrics: bool) -> StorageInfo {
        (**self).local_storage_info(ctx, metrics).await
    }
    async fn make_bucket(&self, ctx: &Ctx, bucket: &str, options: MakeBucketOptions) -> Result<()> {
        (**self).make_bucket(ctx, bucket, options).await
    }
    async fn get_bucket_info(&self, ctx: &Ctx, bucket: &str, options: BucketOptions) -> Result<BucketInfo> {
        (**self).get_bucket_info(ctx, bucket, options).await
    }
    async fn list_buckets(&self, ctx: &Ctx, options: BucketOptions) -> Result<Vec<BucketInfo>> {
        (**self).list_buckets(ctx, options).await
    }
    async fn delete_bucket(&self, ctx: &Ctx, bucket: &str, options: DeleteBucketOptions) -> Result<()> {
        (**self).delete_bucket(ctx, bucket, options).await
    }
    async fn list_objects(&self, ctx: &Ctx, args: ListObjectsArgs<'_>) -> Result<ListObjectsInfo> {
        (**self).list_objects(ctx, args).await
    }
    async fn list_objects_v2(&self, ctx: &Ctx, args: ListObjectsV2Args<'_>) -> Result<ListObjectsV2Info> {
        (**self).list_objects_v2(ctx, args).await
    }
    async fn list_object_versions(&self, ctx: &Ctx, args: ListVersionsArgs<'_>) -> Result<ListObjectVersionsInfo> {
        (**self).list_object_versions(ctx, args).await
    }
    async fn walk(&self, ctx: &Ctx, scope: BucketPrefix<'_>, results: tokio::sync::mpsc::Sender<ItemOrErr<ObjectInfo>>, options: WalkOptions) -> Result<()> {
        (**self).walk(ctx, scope, results, options).await
    }
    async fn get_object_n_info(&self, ctx: &Ctx, object: ObjectRef<'_>, request: ReadRequest, options: ObjectOptions) -> Result<GetObjectReader> {
        (**self).get_object_n_info(ctx, object, request, options).await
    }
    async fn get_object_info(&self, ctx: &Ctx, bucket: &str, object: &str, options: ObjectOptions) -> Result<ObjectInfo> {
        (**self).get_object_info(ctx, bucket, object, options).await
    }
    async fn put_object(&self, ctx: &Ctx, object: ObjectRef<'_>, data: PutObjReader, options: ObjectOptions) -> Result<ObjectInfo> {
        (**self).put_object(ctx, object, data, options).await
    }
    async fn copy_object(&self, ctx: &Ctx, spec: CopySpec<'_>) -> Result<ObjectInfo> {
        (**self).copy_object(ctx, spec).await
    }
    async fn delete_object(&self, ctx: &Ctx, bucket: &str, object: &str, options: ObjectOptions) -> Result<ObjectInfo> {
        (**self).delete_object(ctx, bucket, object, options).await
    }
    async fn delete_objects(&self, ctx: &Ctx, bucket: &str, objects: Vec<ObjectToDelete>, options: ObjectOptions) -> (Vec<DeletedObject>, Vec<Option<Error>>) {
        (**self).delete_objects(ctx, bucket, objects, options).await
    }
    async fn transition_object(&self, ctx: &Ctx, bucket: &str, object: &str, options: ObjectOptions) -> Result<()> {
        (**self).transition_object(ctx, bucket, object, options).await
    }
    async fn restore_transitioned_object(&self, ctx: &Ctx, bucket: &str, object: &str, options: ObjectOptions) -> Result<()> {
        (**self).restore_transitioned_object(ctx, bucket, object, options).await
    }
    async fn restore_request(&self, ctx: &Ctx, object: ObjectRef<'_>, options: ObjectOptions, target: ObjectInfo) -> Result<RestoreRequestStatus> {
        (**self).restore_request(ctx, object, options, target).await
    }
    async fn list_multipart_uploads(&self, ctx: &Ctx, args: ListUploadsArgs<'_>) -> Result<ListMultipartsInfo> {
        (**self).list_multipart_uploads(ctx, args).await
    }
    async fn new_multipart_upload(&self, ctx: &Ctx, bucket: &str, object: &str, options: ObjectOptions) -> Result<NewMultipartUploadResult> {
        (**self).new_multipart_upload(ctx, bucket, object, options).await
    }
    async fn copy_object_part(&self, ctx: &Ctx, spec: CopyPartSpec<'_>) -> Result<PartInfo> {
        (**self).copy_object_part(ctx, spec).await
    }
    async fn put_object_part(&self, ctx: &Ctx, part: PartRef<'_>, data: PutObjReader, options: ObjectOptions) -> Result<PartInfo> {
        (**self).put_object_part(ctx, part, data, options).await
    }
    async fn get_multipart_info(&self, ctx: &Ctx, upload: UploadRef<'_>, options: ObjectOptions) -> Result<MultipartInfo> {
        (**self).get_multipart_info(ctx, upload, options).await
    }
    async fn list_object_parts(&self, ctx: &Ctx, upload: UploadRef<'_>, page: PartsPage, options: ObjectOptions) -> Result<ListPartsInfo> {
        (**self).list_object_parts(ctx, upload, page, options).await
    }
    async fn abort_multipart_upload(&self, ctx: &Ctx, upload: UploadRef<'_>, options: ObjectOptions) -> Result<()> {
        (**self).abort_multipart_upload(ctx, upload, options).await
    }
    async fn complete_multipart_upload(&self, ctx: &Ctx, upload: UploadRef<'_>, uploaded_parts: Vec<CompletePart>, options: ObjectOptions) -> Result<ObjectInfo> {
        (**self).complete_multipart_upload(ctx, upload, uploaded_parts, options).await
    }
    fn get_disks(&self, pool_idx: i32, set_idx: i32) -> Result<Vec<Arc<dyn StorageAPI>>> {
        (**self).get_disks(pool_idx, set_idx)
    }
    fn set_drive_counts(&self) -> Vec<i32> {
        (**self).set_drive_counts()
    }
    async fn heal_format(&self, ctx: &Ctx, dry_run: bool) -> Result<admin_types::HealResultItem> {
        (**self).heal_format(ctx, dry_run).await
    }
    async fn heal_bucket(&self, ctx: &Ctx, bucket: &str, options: admin_types::HealOpts) -> Result<admin_types::HealResultItem> {
        (**self).heal_bucket(ctx, bucket, options).await
    }
    async fn heal_object(&self, ctx: &Ctx, object: ObjectRef<'_>, version_id: &str, options: admin_types::HealOpts) -> (admin_types::HealResultItem, Option<Error>) {
        (**self).heal_object(ctx, object, version_id, options).await
    }
    async fn heal_objects(&self, ctx: &Ctx, scope: BucketPrefix<'_>, options: admin_types::HealOpts, f: HealObjectFn) -> Result<()> {
        (**self).heal_objects(ctx, scope, options, f).await
    }
    async fn check_abandoned_parts(&self, ctx: &Ctx, bucket: &str, object: &str, options: admin_types::HealOpts) -> Result<()> {
        (**self).check_abandoned_parts(ctx, bucket, object, options).await
    }
    async fn health(&self, ctx: &Ctx, options: HealthOptions) -> HealthResult {
        (**self).health(ctx, options).await
    }
    async fn put_object_metadata(&self, ctx: &Ctx, bucket: &str, object: &str, options: ObjectOptions) -> Result<ObjectInfo> {
        (**self).put_object_metadata(ctx, bucket, object, options).await
    }
    async fn decom_tiered_object(&self, ctx: &Ctx, object: ObjectRef<'_>, file_info: FileInfo, options: ObjectOptions) -> Result<()> {
        (**self).decom_tiered_object(ctx, object, file_info, options).await
    }
    async fn put_object_tags(&self, ctx: &Ctx, object: ObjectRef<'_>, tags: &str, options: ObjectOptions) -> Result<ObjectInfo> {
        (**self).put_object_tags(ctx, object, tags, options).await
    }
    async fn get_object_tags(&self, ctx: &Ctx, bucket: &str, object: &str, options: ObjectOptions) -> Result<Option<tags::Tags>> {
        (**self).get_object_tags(ctx, bucket, object, options).await
    }
    async fn delete_object_tags(&self, ctx: &Ctx, bucket: &str, object: &str, options: ObjectOptions) -> Result<ObjectInfo> {
        (**self).delete_object_tags(ctx, bucket, object, options).await
    }
}
