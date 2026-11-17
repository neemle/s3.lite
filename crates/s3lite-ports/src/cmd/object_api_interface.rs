//! PORT OF go-src/cmd/object-api-interface.go (397 lines)
#![allow(unused, dead_code)] #![warn(unused_must_use)]
use s3lite_time::Timestamp;
use super::*;
use crate::prelude::*;

use async_trait::async_trait;
use chrono::{DateTime, Utc};
use futures::future::BoxFuture;
use crate::internal::bucket::replication;
use crate::internal::hash;
use crate::internal::ioutil as xioutil;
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
pub fn evalMetadataFnSync<F>(f: F) -> EvalMetadataFn
where
    F: Fn(&mut ObjectInfo, Option<Error>) -> (ReplicateDecision, Option<Error>) + Send + Sync + 'static,
{
    let f = Arc::new(f);
    Arc::new(move |mut oi: ObjectInfo, err: Option<Error>| -> BoxFuture<'static, (ObjectInfo, ReplicateDecision, Option<Error>)> {
        let f = f.clone();
        Box::pin(async move {
            let (dsc, e) = f(&mut oi, err);
            (oi, dsc, e)
        })
    })
}

// EvalRetentionBypassFn validates input objInfo and GetObjectInfo error and returns an error if retention bypass is not allowed.
pub type EvalRetentionBypassFn = Arc<dyn Fn(ObjectInfo, Option<Error>) -> BoxFuture<'static, Result<()>> + Send + Sync>;

// GetObjectInfoFn is the signature of GetObjectInfo function.
pub type GetObjectInfoFn = Arc<dyn Fn(Ctx, String, String, ObjectOptions) -> BoxFuture<'static, Result<ObjectInfo>> + Send + Sync>;

// WalkVersionsSortOrder represents the sort order in which versions of an
// object should be returned by ObjectLayer.Walk method
pub type WalkVersionsSortOrder = u8;

// WalkVersionsSortAsc - Sort in ascending order of ModTime
pub const WalkVersionsSortAsc: WalkVersionsSortOrder = 0;
// WalkVersionsSortDesc - Sort in descending order of ModTime
pub const WalkVersionsSortDesc: WalkVersionsSortOrder = 1;

// ObjectOptions represents object options for ObjectLayer object operations
#[derive(Clone, Default)]
pub struct ObjectOptions {
    pub ServerSideEncryption: Option<encrypt::ServerSide>,
    pub VersionSuspended: bool, // indicates if the bucket was previously versioned but is currently suspended.
    pub Versioned: bool,        // indicates if the bucket is versioned
    pub VersionID: String,      // Specifies the versionID which needs to be overwritten or read
    pub MTime: Timestamp,   // Is only set in POST/PUT operations
    pub Expires: Timestamp, // Is only used in POST/PUT operations

    pub DeleteMarker: bool,            // Is only set in DELETE operations for delete marker replication
    pub CheckDMReplicationReady: bool, // Is delete marker ready to be replicated - set only during HEAD
    pub Tagging: bool,                 // Is only in GET/HEAD operations to return tagging metadata along with regular metadata and body.
    pub TaggingCount: bool,            // GET/HEAD caller is authorized to receive object tag metadata.

    pub UserDefined: HashMap<String, String>,        // only set in case of POST/PUT operations
    pub ObjectAttributes: HashSet<String>,           // Attribute tags defined by the users for the GetObjectAttributes request
    pub MaxParts: i32,                               // used in GetObjectAttributes. Signals how many parts we should return
    pub PartNumberMarker: i32,                       // used in GetObjectAttributes. Signals the part number after which results should be returned
    pub PartNumber: i32,                             // only useful in case of GetObject/HeadObject
    pub CheckPrecondFn: Option<CheckPreconditionFn>, // only set during GetObject/HeadObject/CopyObjectPart preconditional valuation
    pub EvalMetadataFn: Option<EvalMetadataFn>,      // only set for retention settings, meant to be used only when updating metadata in-place.
    pub DeleteReplication: ReplicationState,         // Represents internal replication state needed for Delete replication
    pub Transition: TransitionOptions,
    pub Expiration: ExpirationOptions,
    pub LifecycleAuditEvent: lcAuditEvent,

    pub WantChecksum: Option<hash::Checksum>, // x-amz-checksum-XXX checksum sent to PutObject/ CompleteMultipartUpload.
    pub wantChecksumType: String,             // explicit x-amz-checksum-type value on CompleteMultipartUpload.

    pub WantServerSideChecksumType: hash::ChecksumType, // if set, we compute a server-side checksum of this type

    pub NoDecryption: bool,                                 // indicates if the stream must be decrypted.
    pub PreserveETag: String,                               // preserves this etag during a PUT call.
    pub NoLock: bool,                                       // indicates to lower layers if the caller is expecting to hold locks.
    pub HasIfMatch: bool,                                   // indicates if the request has If-Match header
    pub ProxyRequest: bool,                                 // only set for GET/HEAD in active-active replication scenario
    pub ProxyHeaderSet: bool,                               // only set for GET/HEAD in active-active replication scenario
    pub ReplicationRequest: bool,                           // true only if replication request
    pub ReplicationSourceTaggingTimestamp: Timestamp,   // set if SrvSourceTaggingTimestamp received
    pub ReplicationSourceLegalholdTimestamp: Timestamp, // set if SrvSourceObjectLegalholdTimestamp received
    pub ReplicationSourceRetentionTimestamp: Timestamp, // set if SrvSourceObjectRetentionTimestamp received
    pub ReplicaLockReconcile: bool,                         // re-order a trusted replica write against the destination version under the object write lock
    pub DeletePrefix: bool,                                 // set true to enforce a prefix deletion, only application for DeleteObject API,
    pub DeletePrefixObject: bool,                           // set true when object's erasure set is resolvable by object name (using getHashedSetIndex)

    // DeleteAllVersions asks DeleteObject to purge every version of exactly
    // this key by version ID, for an ILM or batch expiry of all versions;
    // see erasureServerPools.deleteAllVersions. In memory only.
    pub DeleteAllVersions: bool,
    // DeleteAllLatest is the latest version that a batch expiry matched.
    // The purge of all versions only runs while it is still the latest.
    pub DeleteAllLatest: Option<Arc<deleteAllMatch>>,
    // DeleteAllResult, when set, receives what a purge of all versions
    // confirmed, also when it fails part way.
    pub DeleteAllResult: Option<Arc<parking_lot::Mutex<deleteAllResult>>>,
    // deleteAllAuthorize authorizes a batch purge of all versions, which
    // needs it, on every copy of every version the purge approved and every
    // revision of one that a drive holds, one of each distinct version ID
    // and tags, before it deletes any; its error refuses the key and is
    // returned. Set by batch expiration only, never from a request.
    pub deleteAllAuthorize: Option<Arc<dyn Fn(Vec<ObjectInfo>) -> futures::future::BoxFuture<'static, Result<()>> + Send + Sync>>,

    // Pools-layer version resolver; the caller holds the shared object lock.
    pub replicaObjectInfo: Option<GetObjectInfoFn>,
    // Verifies protected content in every pool before a replica commits.
    pub replicaContentGuard: Option<replicaContentGuardFn>,
    // Selected under the object locks, before copy encryption/compression.
    pub copyPlan: Option<Arc<copyObjectPlan>>,

    // RefuseLockedOverwrite refuses, under the destination's write lock, a
    // write that would replace a stored version Object Lock protects: the
    // version it writes, or the version a delete marker it writes names.
    // It returns ObjectLocked. Set by batch replication pulls.
    pub RefuseLockedOverwrite: bool,

    pub Speedtest: bool, // object call specifically meant for SpeedTest code, set to 'true' when invoked by SpeedtestHandler.

    // Use the maximum parity (N/2), used when saving server configuration files
    pub MaxParity: bool,

    // Provides a per object encryption function, allowing metadata encryption.
    pub EncryptFn: Option<objectMetaEncryptFn>,

    // SkipDecommissioned set to 'true' if the call requires skipping the pool being decommissioned.
    // mainly set for certain WRITE operations.
    pub SkipDecommissioned: bool,
    // SkipRebalancing should be set to 'true' if the call should skip pools
    // participating in a rebalance operation. Typically set for 'write' operations.
    pub SkipRebalancing: bool,

    pub SrcPoolIdx: i32, // set by PutObject/CompleteMultipart operations due to rebalance; used to prevent rebalance src, dst pools to be the same

    pub DataMovement: bool, // indicates an going decommisionning or rebalacing

    pub PrefixEnabledFn: Option<Arc<dyn Fn(&str) -> bool + Send + Sync>>, // function which returns true if versioning is enabled on prefix

    // IndexCB will return any index created but the compression.
    // Object must have been read at this point.
    pub IndexCB: Option<Arc<dyn Fn() -> Vec<u8> + Send + Sync>>,

    // InclFreeVersions indicates that free versions need to be included
    // when looking up a version by fi.VersionID
    pub InclFreeVersions: bool,
    // SkipFreeVersion skips adding a free version when a tiered version is
    // being replaced. Used when expiring tiered content or retiring a copy
    // whose tier reference is still owned by another copy.
    pub SkipFreeVersion: bool,

    pub MetadataChg: bool,                                   // is true if it is a metadata update operation.
    pub EvalRetentionBypassFn: Option<EvalRetentionBypassFn>, // only set for enforcing retention bypass on DeleteObject.

    pub FastGetObjInfo: bool, // Only for S3 Head/Get Object calls for now
    pub NoAuditLog: bool,     // Only set for decom, rebalance, to avoid double audits.
}

// WalkOptions provides filtering, marker and other Walk() specific options.
#[derive(Clone, Default, Serialize, Deserialize)]
pub struct WalkOptions {
    #[serde(skip)]
    pub Filter: Option<Arc<dyn Fn(FileInfo) -> bool + Send + Sync>>, // return WalkFilter returns 'true/false'
    pub Marker: String,                                              // set to skip until this object
    pub LatestOnly: bool,                                            // returns only latest versions for all matching objects
    pub AskDisks: String,                                            // dictates how many disks are being listed
    pub VersionsSort: WalkVersionsSortOrder,                         // sort order for versions of the same object; default: Ascending order in ModTime
    pub Limit: i32,                                                  // maximum number of items, 0 means no limit
}

// ExpirationOptions represents object options for object expiration at objectLayer.
#[derive(Clone, Default, Serialize, Deserialize)]
pub struct ExpirationOptions {
    pub Expire: bool,
    // CheckedAllPools: the expiry was checked with the versions of the
    // object in all pools (checkExpiryAllPools). A set does not check it
    // again with the versions it holds alone.
    pub CheckedAllPools: bool,
    // ApprovedProtection: the Object Lock state of the version with which
    // the check approved its expiry. The set compares it with the state it
    // reads (checkedExpiryRefused). In memory only.
    #[serde(skip)]
    pub ApprovedProtection: objectLockState,
}

// TransitionOptions represents object options for transition ObjectLayer operation
#[derive(Clone, Default)]
pub struct TransitionOptions {
    pub Status: String,
    pub Tier: String,
    pub ETag: String,
    pub RestoreRequest: Option<Arc<RestoreObjectRequest>>,
    pub RestoreExpiry: Timestamp,
    pub ExpireRestored: bool,

    // attempt is the native restore a call belongs to: the attempt that
    // POST marked on the version, see restoreRequest.
    pub attempt: Option<Arc<restoreAttempt>>,
    // owner is the restore lock of the version, which POST hands to the
    // worker that runs attempt, see erasureServerPools.RestoreTransitionedObject.
    pub owner: Option<Arc<restoreOwner>>,
    // restoreDate is the request date POST recorded with attempt.
    pub restoreDate: String,
}

// MakeBucketOptions represents bucket options for ObjectLayer bucket operations
#[derive(Clone, Default, Serialize, Deserialize)]
pub struct MakeBucketOptions {
    pub LockEnabled: bool,
    pub VersioningEnabled: bool,
    pub ForceCreate: bool,          // Create buckets even if they are already created.
    pub CreatedAt: Timestamp,   // only for site replication
    pub NoLock: bool,               // does not lock the make bucket call if set to 'true'
}

// DeleteBucketOptions provides options for DeleteBucket calls.
#[derive(Clone, Default)]
pub struct DeleteBucketOptions {
    pub NoLock: bool,              // does not lock the delete bucket call if set to 'true'
    pub NoRecreate: bool,          // do not recreate bucket on delete failures
    pub Force: bool,               // Force deletion
    pub SRDeleteOp: SRBucketDeleteOp, // only when site replication is enabled
}

// BucketOptions (options of ListBuckets / GetBucketInfo) moved to s3lite-types: it is a payload of the peer S3
// calls and the grid transport (rank R6) must name it without depending on this crate.
pub use s3lite_types::cmd::bucket_options::BucketOptions;

impl ObjectOptions {
    // SetReplicaStatus sets replica status and timestamp for delete operations in ObjectOptions
    pub fn SetReplicaStatus(&mut self, st: replication::StatusType) {
        let o = self;
        o.DeleteReplication.ReplicaStatus = st;
        o.DeleteReplication.ReplicaTimeStamp = UTCNow();
    }

    // DeleteMarkerReplicationStatus - returns replication status of delete marker from DeleteReplication state in ObjectOptions
    pub fn DeleteMarkerReplicationStatus(&self) -> replication::StatusType {
        let o = self;
        o.DeleteReplication.CompositeReplicationStatus()
    }

    // VersionPurgeStatus - returns version purge status from DeleteReplication state in ObjectOptions
    pub fn VersionPurgeStatus(&self) -> VersionPurgeStatusType {
        let o = self;
        o.DeleteReplication.CompositeVersionPurgeStatus()
    }

    // SetDeleteReplicationState sets the delete replication options.
    pub fn SetDeleteReplicationState(&mut self, dsc: ReplicateDecision, vID: &str) {
        let o = self;
        o.DeleteReplication = ReplicationState {
            ReplicateDecisionStr: dsc.String(),
            ..Default::default()
        };
        match o.VersionID.as_str() {
            "" => {
                o.DeleteReplication.ReplicationStatusInternal = dsc.PendingStatus();
                o.DeleteReplication.Targets = replicationStatusesMap(&o.DeleteReplication.ReplicationStatusInternal);
            }
            _ => {
                o.DeleteReplication.VersionPurgeStatusInternal = dsc.PendingStatus();
                o.DeleteReplication.PurgeTargets = versionPurgeStatusesMap(&o.DeleteReplication.VersionPurgeStatusInternal);
            }
        }
    }

    // PutReplicationState gets ReplicationState for PUT operation from ObjectOptions
    pub fn PutReplicationState(&self) -> ReplicationState {
        let o = self;
        let mut r = ReplicationState::default();
        let Some(rstatus) = o.UserDefined.get(&format!("{ReservedMetadataPrefixLower}{ReplicationStatus}")) else {
            return r;
        };
        r.ReplicationStatusInternal = rstatus.clone();
        r.Targets = replicationStatusesMap(rstatus);
        r
    }

    // SetEvalMetadataFn sets the metadata evaluation function
    pub fn SetEvalMetadataFn(&mut self, f: EvalMetadataFn) {
        let o = self;
        o.EvalMetadataFn = Some(f);
    }

    // SetEvalRetentionBypassFn sets the retention bypass function
    pub fn SetEvalRetentionBypassFn(&mut self, f: EvalRetentionBypassFn) {
        let o = self;
        o.EvalRetentionBypassFn = Some(f);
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
    pub startOffset: i64,
    pub length: i64,
    pub etag: &'a str,
}

pub async fn GetObject(ctx: &Ctx, api: &dyn ObjectLayer, target: GetObjectTarget<'_>, writer: &mut (dyn tokio::io::AsyncWrite + Unpin + Send), opts: ObjectOptions) -> Result<()> {
    let GetObjectTarget { bucket, object, startOffset, length, etag } = target;
    let mut header = ::http::HeaderMap::new();
    if !etag.is_empty()
        && let Ok(v) = ::http::HeaderValue::from_str(etag)
    {
        header.insert(::http::header::ETAG, v);
    }
    let Range = Some(HTTPRangeSpec { Start: startOffset, End: startOffset + length, ..Default::default() });

    let mut reader = api.GetObjectNInfo(ctx, ObjectRef::new(bucket, object), ReadRequest { rs: Range, h: header }, opts).await?;
    // defer reader.Close()
    let mut buf = vec![0u8; 32 * 1024];
    let res: Result<()> = loop {
        match tokio::io::AsyncReadExt::read(&mut reader, &mut buf).await {
            Ok(0) => break Ok(()),
            Ok(n) => {
                if let Err(e) = tokio::io::AsyncWriteExt::write_all(&mut *writer, &buf[..n]).await {
                    break Err(e.into());
                }
            }
            Err(e) => break Err(e.into()),
        }
    };
    let _ = reader.Close();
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
    fn NewNSLock(&self, bucket: &str, objects: &[&str]) -> Arc<dyn RWLocker> {
        (**self).NewNSLock(bucket, objects)
    }
    fn NewObjectNSLock(&self, bucket: &str, object: &str) -> Arc<dyn RWLocker> {
        (**self).NewObjectNSLock(bucket, object)
    }
    async fn lockObjects(&self, ctx: &Ctx, reqs: &[objectLockRequest]) -> Result<(LockContext, Box<dyn FnOnce() + Send>)> {
        (**self).lockObjects(ctx, reqs).await
    }
    async fn prepareCopyObject(&self, ctx: &Ctx, spec: CopySpec<'_>) -> Result<copyObjectPlan> {
        (**self).prepareCopyObject(ctx, spec).await
    }
    async fn Shutdown(&self, ctx: &Ctx) -> Result<()> {
        (**self).Shutdown(ctx).await
    }
    async fn NSScanner(&self, ctx: &Ctx, updates: tokio::sync::mpsc::Sender<DataUsageInfo>, wantCycle: u32, scanMode: admin_types::HealScanMode) -> Result<()> {
        (**self).NSScanner(ctx, updates, wantCycle, scanMode).await
    }
    fn BackendInfo(&self) -> admin_types::BackendInfo {
        (**self).BackendInfo()
    }
    fn Legacy(&self) -> bool {
        (**self).Legacy()
    }
    async fn StorageInfo(&self, ctx: &Ctx, metrics: bool) -> StorageInfo {
        (**self).StorageInfo(ctx, metrics).await
    }
    async fn LocalStorageInfo(&self, ctx: &Ctx, metrics: bool) -> StorageInfo {
        (**self).LocalStorageInfo(ctx, metrics).await
    }
    async fn MakeBucket(&self, ctx: &Ctx, bucket: &str, opts: MakeBucketOptions) -> Result<()> {
        (**self).MakeBucket(ctx, bucket, opts).await
    }
    async fn GetBucketInfo(&self, ctx: &Ctx, bucket: &str, opts: BucketOptions) -> Result<BucketInfo> {
        (**self).GetBucketInfo(ctx, bucket, opts).await
    }
    async fn ListBuckets(&self, ctx: &Ctx, opts: BucketOptions) -> Result<Vec<BucketInfo>> {
        (**self).ListBuckets(ctx, opts).await
    }
    async fn DeleteBucket(&self, ctx: &Ctx, bucket: &str, opts: DeleteBucketOptions) -> Result<()> {
        (**self).DeleteBucket(ctx, bucket, opts).await
    }
    async fn ListObjects(&self, ctx: &Ctx, args: ListObjectsArgs<'_>) -> Result<ListObjectsInfo> {
        (**self).ListObjects(ctx, args).await
    }
    async fn ListObjectsV2(&self, ctx: &Ctx, args: ListObjectsV2Args<'_>) -> Result<ListObjectsV2Info> {
        (**self).ListObjectsV2(ctx, args).await
    }
    async fn ListObjectVersions(&self, ctx: &Ctx, args: ListVersionsArgs<'_>) -> Result<ListObjectVersionsInfo> {
        (**self).ListObjectVersions(ctx, args).await
    }
    async fn Walk(&self, ctx: &Ctx, scope: BucketPrefix<'_>, results: tokio::sync::mpsc::Sender<itemOrErr<ObjectInfo>>, opts: WalkOptions) -> Result<()> {
        (**self).Walk(ctx, scope, results, opts).await
    }
    async fn GetObjectNInfo(&self, ctx: &Ctx, obj: ObjectRef<'_>, req: ReadRequest, opts: ObjectOptions) -> Result<GetObjectReader> {
        (**self).GetObjectNInfo(ctx, obj, req, opts).await
    }
    async fn GetObjectInfo(&self, ctx: &Ctx, bucket: &str, object: &str, opts: ObjectOptions) -> Result<ObjectInfo> {
        (**self).GetObjectInfo(ctx, bucket, object, opts).await
    }
    async fn PutObject(&self, ctx: &Ctx, obj: ObjectRef<'_>, data: PutObjReader, opts: ObjectOptions) -> Result<ObjectInfo> {
        (**self).PutObject(ctx, obj, data, opts).await
    }
    async fn CopyObject(&self, ctx: &Ctx, spec: CopySpec<'_>) -> Result<ObjectInfo> {
        (**self).CopyObject(ctx, spec).await
    }
    async fn DeleteObject(&self, ctx: &Ctx, bucket: &str, object: &str, opts: ObjectOptions) -> Result<ObjectInfo> {
        (**self).DeleteObject(ctx, bucket, object, opts).await
    }
    async fn DeleteObjects(&self, ctx: &Ctx, bucket: &str, objects: Vec<ObjectToDelete>, opts: ObjectOptions) -> (Vec<DeletedObject>, Vec<Option<Error>>) {
        (**self).DeleteObjects(ctx, bucket, objects, opts).await
    }
    async fn TransitionObject(&self, ctx: &Ctx, bucket: &str, object: &str, opts: ObjectOptions) -> Result<()> {
        (**self).TransitionObject(ctx, bucket, object, opts).await
    }
    async fn RestoreTransitionedObject(&self, ctx: &Ctx, bucket: &str, object: &str, opts: ObjectOptions) -> Result<()> {
        (**self).RestoreTransitionedObject(ctx, bucket, object, opts).await
    }
    async fn restoreRequest(&self, ctx: &Ctx, obj: ObjectRef<'_>, opts: ObjectOptions, target: ObjectInfo) -> Result<restoreRequestStatus> {
        (**self).restoreRequest(ctx, obj, opts, target).await
    }
    async fn ListMultipartUploads(&self, ctx: &Ctx, args: ListUploadsArgs<'_>) -> Result<ListMultipartsInfo> {
        (**self).ListMultipartUploads(ctx, args).await
    }
    async fn NewMultipartUpload(&self, ctx: &Ctx, bucket: &str, object: &str, opts: ObjectOptions) -> Result<NewMultipartUploadResult> {
        (**self).NewMultipartUpload(ctx, bucket, object, opts).await
    }
    async fn CopyObjectPart(&self, ctx: &Ctx, spec: CopyPartSpec<'_>) -> Result<PartInfo> {
        (**self).CopyObjectPart(ctx, spec).await
    }
    async fn PutObjectPart(&self, ctx: &Ctx, part: PartRef<'_>, data: PutObjReader, opts: ObjectOptions) -> Result<PartInfo> {
        (**self).PutObjectPart(ctx, part, data, opts).await
    }
    async fn GetMultipartInfo(&self, ctx: &Ctx, upload: UploadRef<'_>, opts: ObjectOptions) -> Result<MultipartInfo> {
        (**self).GetMultipartInfo(ctx, upload, opts).await
    }
    async fn ListObjectParts(&self, ctx: &Ctx, upload: UploadRef<'_>, page: PartsPage, opts: ObjectOptions) -> Result<ListPartsInfo> {
        (**self).ListObjectParts(ctx, upload, page, opts).await
    }
    async fn AbortMultipartUpload(&self, ctx: &Ctx, upload: UploadRef<'_>, opts: ObjectOptions) -> Result<()> {
        (**self).AbortMultipartUpload(ctx, upload, opts).await
    }
    async fn CompleteMultipartUpload(&self, ctx: &Ctx, upload: UploadRef<'_>, uploadedParts: Vec<CompletePart>, opts: ObjectOptions) -> Result<ObjectInfo> {
        (**self).CompleteMultipartUpload(ctx, upload, uploadedParts, opts).await
    }
    fn GetDisks(&self, poolIdx: i32, setIdx: i32) -> Result<Vec<Arc<dyn StorageAPI>>> {
        (**self).GetDisks(poolIdx, setIdx)
    }
    fn SetDriveCounts(&self) -> Vec<i32> {
        (**self).SetDriveCounts()
    }
    async fn HealFormat(&self, ctx: &Ctx, dryRun: bool) -> Result<admin_types::HealResultItem> {
        (**self).HealFormat(ctx, dryRun).await
    }
    async fn HealBucket(&self, ctx: &Ctx, bucket: &str, opts: admin_types::HealOpts) -> Result<admin_types::HealResultItem> {
        (**self).HealBucket(ctx, bucket, opts).await
    }
    async fn HealObject(&self, ctx: &Ctx, obj: ObjectRef<'_>, versionID: &str, opts: admin_types::HealOpts) -> (admin_types::HealResultItem, Option<Error>) {
        (**self).HealObject(ctx, obj, versionID, opts).await
    }
    async fn HealObjects(&self, ctx: &Ctx, scope: BucketPrefix<'_>, opts: admin_types::HealOpts, f: HealObjectFn) -> Result<()> {
        (**self).HealObjects(ctx, scope, opts, f).await
    }
    async fn CheckAbandonedParts(&self, ctx: &Ctx, bucket: &str, object: &str, opts: admin_types::HealOpts) -> Result<()> {
        (**self).CheckAbandonedParts(ctx, bucket, object, opts).await
    }
    async fn Health(&self, ctx: &Ctx, opts: HealthOptions) -> HealthResult {
        (**self).Health(ctx, opts).await
    }
    async fn PutObjectMetadata(&self, ctx: &Ctx, bucket: &str, object: &str, opts: ObjectOptions) -> Result<ObjectInfo> {
        (**self).PutObjectMetadata(ctx, bucket, object, opts).await
    }
    async fn DecomTieredObject(&self, ctx: &Ctx, obj: ObjectRef<'_>, fi: FileInfo, opts: ObjectOptions) -> Result<()> {
        (**self).DecomTieredObject(ctx, obj, fi, opts).await
    }
    async fn PutObjectTags(&self, ctx: &Ctx, obj: ObjectRef<'_>, tags: &str, opts: ObjectOptions) -> Result<ObjectInfo> {
        (**self).PutObjectTags(ctx, obj, tags, opts).await
    }
    async fn GetObjectTags(&self, ctx: &Ctx, bucket: &str, object: &str, opts: ObjectOptions) -> Result<Option<tags::Tags>> {
        (**self).GetObjectTags(ctx, bucket, object, opts).await
    }
    async fn DeleteObjectTags(&self, ctx: &Ctx, bucket: &str, object: &str, opts: ObjectOptions) -> Result<ObjectInfo> {
        (**self).DeleteObjectTags(ctx, bucket, object, opts).await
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
    fn NewNSLock(&self, bucket: &str, objects: &[&str]) -> Arc<dyn RWLocker> {
        (**self).NewNSLock(bucket, objects)
    }
    fn NewObjectNSLock(&self, bucket: &str, object: &str) -> Arc<dyn RWLocker> {
        (**self).NewObjectNSLock(bucket, object)
    }
    async fn lockObjects(&self, ctx: &Ctx, reqs: &[objectLockRequest]) -> Result<(LockContext, Box<dyn FnOnce() + Send>)> {
        (**self).lockObjects(ctx, reqs).await
    }
    async fn prepareCopyObject(&self, ctx: &Ctx, spec: CopySpec<'_>) -> Result<copyObjectPlan> {
        (**self).prepareCopyObject(ctx, spec).await
    }
    async fn Shutdown(&self, ctx: &Ctx) -> Result<()> {
        (**self).Shutdown(ctx).await
    }
    async fn NSScanner(&self, ctx: &Ctx, updates: tokio::sync::mpsc::Sender<DataUsageInfo>, wantCycle: u32, scanMode: admin_types::HealScanMode) -> Result<()> {
        (**self).NSScanner(ctx, updates, wantCycle, scanMode).await
    }
    fn BackendInfo(&self) -> admin_types::BackendInfo {
        (**self).BackendInfo()
    }
    fn Legacy(&self) -> bool {
        (**self).Legacy()
    }
    async fn StorageInfo(&self, ctx: &Ctx, metrics: bool) -> StorageInfo {
        (**self).StorageInfo(ctx, metrics).await
    }
    async fn LocalStorageInfo(&self, ctx: &Ctx, metrics: bool) -> StorageInfo {
        (**self).LocalStorageInfo(ctx, metrics).await
    }
    async fn MakeBucket(&self, ctx: &Ctx, bucket: &str, opts: MakeBucketOptions) -> Result<()> {
        (**self).MakeBucket(ctx, bucket, opts).await
    }
    async fn GetBucketInfo(&self, ctx: &Ctx, bucket: &str, opts: BucketOptions) -> Result<BucketInfo> {
        (**self).GetBucketInfo(ctx, bucket, opts).await
    }
    async fn ListBuckets(&self, ctx: &Ctx, opts: BucketOptions) -> Result<Vec<BucketInfo>> {
        (**self).ListBuckets(ctx, opts).await
    }
    async fn DeleteBucket(&self, ctx: &Ctx, bucket: &str, opts: DeleteBucketOptions) -> Result<()> {
        (**self).DeleteBucket(ctx, bucket, opts).await
    }
    async fn ListObjects(&self, ctx: &Ctx, args: ListObjectsArgs<'_>) -> Result<ListObjectsInfo> {
        (**self).ListObjects(ctx, args).await
    }
    async fn ListObjectsV2(&self, ctx: &Ctx, args: ListObjectsV2Args<'_>) -> Result<ListObjectsV2Info> {
        (**self).ListObjectsV2(ctx, args).await
    }
    async fn ListObjectVersions(&self, ctx: &Ctx, args: ListVersionsArgs<'_>) -> Result<ListObjectVersionsInfo> {
        (**self).ListObjectVersions(ctx, args).await
    }
    async fn Walk(&self, ctx: &Ctx, scope: BucketPrefix<'_>, results: tokio::sync::mpsc::Sender<itemOrErr<ObjectInfo>>, opts: WalkOptions) -> Result<()> {
        (**self).Walk(ctx, scope, results, opts).await
    }
    async fn GetObjectNInfo(&self, ctx: &Ctx, obj: ObjectRef<'_>, req: ReadRequest, opts: ObjectOptions) -> Result<GetObjectReader> {
        (**self).GetObjectNInfo(ctx, obj, req, opts).await
    }
    async fn GetObjectInfo(&self, ctx: &Ctx, bucket: &str, object: &str, opts: ObjectOptions) -> Result<ObjectInfo> {
        (**self).GetObjectInfo(ctx, bucket, object, opts).await
    }
    async fn PutObject(&self, ctx: &Ctx, obj: ObjectRef<'_>, data: PutObjReader, opts: ObjectOptions) -> Result<ObjectInfo> {
        (**self).PutObject(ctx, obj, data, opts).await
    }
    async fn CopyObject(&self, ctx: &Ctx, spec: CopySpec<'_>) -> Result<ObjectInfo> {
        (**self).CopyObject(ctx, spec).await
    }
    async fn DeleteObject(&self, ctx: &Ctx, bucket: &str, object: &str, opts: ObjectOptions) -> Result<ObjectInfo> {
        (**self).DeleteObject(ctx, bucket, object, opts).await
    }
    async fn DeleteObjects(&self, ctx: &Ctx, bucket: &str, objects: Vec<ObjectToDelete>, opts: ObjectOptions) -> (Vec<DeletedObject>, Vec<Option<Error>>) {
        (**self).DeleteObjects(ctx, bucket, objects, opts).await
    }
    async fn TransitionObject(&self, ctx: &Ctx, bucket: &str, object: &str, opts: ObjectOptions) -> Result<()> {
        (**self).TransitionObject(ctx, bucket, object, opts).await
    }
    async fn RestoreTransitionedObject(&self, ctx: &Ctx, bucket: &str, object: &str, opts: ObjectOptions) -> Result<()> {
        (**self).RestoreTransitionedObject(ctx, bucket, object, opts).await
    }
    async fn restoreRequest(&self, ctx: &Ctx, obj: ObjectRef<'_>, opts: ObjectOptions, target: ObjectInfo) -> Result<restoreRequestStatus> {
        (**self).restoreRequest(ctx, obj, opts, target).await
    }
    async fn ListMultipartUploads(&self, ctx: &Ctx, args: ListUploadsArgs<'_>) -> Result<ListMultipartsInfo> {
        (**self).ListMultipartUploads(ctx, args).await
    }
    async fn NewMultipartUpload(&self, ctx: &Ctx, bucket: &str, object: &str, opts: ObjectOptions) -> Result<NewMultipartUploadResult> {
        (**self).NewMultipartUpload(ctx, bucket, object, opts).await
    }
    async fn CopyObjectPart(&self, ctx: &Ctx, spec: CopyPartSpec<'_>) -> Result<PartInfo> {
        (**self).CopyObjectPart(ctx, spec).await
    }
    async fn PutObjectPart(&self, ctx: &Ctx, part: PartRef<'_>, data: PutObjReader, opts: ObjectOptions) -> Result<PartInfo> {
        (**self).PutObjectPart(ctx, part, data, opts).await
    }
    async fn GetMultipartInfo(&self, ctx: &Ctx, upload: UploadRef<'_>, opts: ObjectOptions) -> Result<MultipartInfo> {
        (**self).GetMultipartInfo(ctx, upload, opts).await
    }
    async fn ListObjectParts(&self, ctx: &Ctx, upload: UploadRef<'_>, page: PartsPage, opts: ObjectOptions) -> Result<ListPartsInfo> {
        (**self).ListObjectParts(ctx, upload, page, opts).await
    }
    async fn AbortMultipartUpload(&self, ctx: &Ctx, upload: UploadRef<'_>, opts: ObjectOptions) -> Result<()> {
        (**self).AbortMultipartUpload(ctx, upload, opts).await
    }
    async fn CompleteMultipartUpload(&self, ctx: &Ctx, upload: UploadRef<'_>, uploadedParts: Vec<CompletePart>, opts: ObjectOptions) -> Result<ObjectInfo> {
        (**self).CompleteMultipartUpload(ctx, upload, uploadedParts, opts).await
    }
    fn GetDisks(&self, poolIdx: i32, setIdx: i32) -> Result<Vec<Arc<dyn StorageAPI>>> {
        (**self).GetDisks(poolIdx, setIdx)
    }
    fn SetDriveCounts(&self) -> Vec<i32> {
        (**self).SetDriveCounts()
    }
    async fn HealFormat(&self, ctx: &Ctx, dryRun: bool) -> Result<admin_types::HealResultItem> {
        (**self).HealFormat(ctx, dryRun).await
    }
    async fn HealBucket(&self, ctx: &Ctx, bucket: &str, opts: admin_types::HealOpts) -> Result<admin_types::HealResultItem> {
        (**self).HealBucket(ctx, bucket, opts).await
    }
    async fn HealObject(&self, ctx: &Ctx, obj: ObjectRef<'_>, versionID: &str, opts: admin_types::HealOpts) -> (admin_types::HealResultItem, Option<Error>) {
        (**self).HealObject(ctx, obj, versionID, opts).await
    }
    async fn HealObjects(&self, ctx: &Ctx, scope: BucketPrefix<'_>, opts: admin_types::HealOpts, f: HealObjectFn) -> Result<()> {
        (**self).HealObjects(ctx, scope, opts, f).await
    }
    async fn CheckAbandonedParts(&self, ctx: &Ctx, bucket: &str, object: &str, opts: admin_types::HealOpts) -> Result<()> {
        (**self).CheckAbandonedParts(ctx, bucket, object, opts).await
    }
    async fn Health(&self, ctx: &Ctx, opts: HealthOptions) -> HealthResult {
        (**self).Health(ctx, opts).await
    }
    async fn PutObjectMetadata(&self, ctx: &Ctx, bucket: &str, object: &str, opts: ObjectOptions) -> Result<ObjectInfo> {
        (**self).PutObjectMetadata(ctx, bucket, object, opts).await
    }
    async fn DecomTieredObject(&self, ctx: &Ctx, obj: ObjectRef<'_>, fi: FileInfo, opts: ObjectOptions) -> Result<()> {
        (**self).DecomTieredObject(ctx, obj, fi, opts).await
    }
    async fn PutObjectTags(&self, ctx: &Ctx, obj: ObjectRef<'_>, tags: &str, opts: ObjectOptions) -> Result<ObjectInfo> {
        (**self).PutObjectTags(ctx, obj, tags, opts).await
    }
    async fn GetObjectTags(&self, ctx: &Ctx, bucket: &str, object: &str, opts: ObjectOptions) -> Result<Option<tags::Tags>> {
        (**self).GetObjectTags(ctx, bucket, object, opts).await
    }
    async fn DeleteObjectTags(&self, ctx: &Ctx, bucket: &str, object: &str, opts: ObjectOptions) -> Result<ObjectInfo> {
        (**self).DeleteObjectTags(ctx, bucket, object, opts).await
    }
}
