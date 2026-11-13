//! PORT OF go-src/cmd/object-api-interface.go (397 lines)
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)]
use super::*;
use crate::prelude::*;

use async_trait::async_trait;
use chrono::{DateTime, Utc};
use futures::future::BoxFuture;
use crate::internal::bucket::replication;
use crate::internal::hash;
use crate::internal::ioutil as xioutil;
use crate::madmin;
use crate::minio_go::pkg::encrypt;
use crate::minio_go::pkg::tags;
use crate::vendor::context::{self, Context};
use crate::vendor::net_http as http;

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
pub type GetObjectInfoFn = Arc<dyn Fn(Context, String, String, ObjectOptions) -> BoxFuture<'static, Result<ObjectInfo>> + Send + Sync>;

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
    pub MTime: DateTime<Utc>,   // Is only set in POST/PUT operations
    pub Expires: DateTime<Utc>, // Is only used in POST/PUT operations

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
    pub ReplicationSourceTaggingTimestamp: DateTime<Utc>,   // set if MinIOSourceTaggingTimestamp received
    pub ReplicationSourceLegalholdTimestamp: DateTime<Utc>, // set if MinIOSourceObjectLegalholdTimestamp received
    pub ReplicationSourceRetentionTimestamp: DateTime<Utc>, // set if MinIOSourceObjectRetentionTimestamp received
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
    pub RestoreExpiry: DateTime<Utc>,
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
    pub CreatedAt: DateTime<Utc>,   // only for site replication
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

// BucketOptions provides options for ListBuckets and GetBucketInfo call.
#[derive(Clone, Default, Serialize, Deserialize)]
pub struct BucketOptions {
    pub Deleted: bool, // true only when site replication is enabled
    pub Cached: bool,  // true only when we are requesting a cached response instead of hitting the disk for example ListBuckets() call.
    pub NoMetadata: bool,
}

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
        let rstatus = match o.UserDefined.get(&format!("{}{}", ReservedMetadataPrefixLower, ReplicationStatus)) {
            Some(v) => v,
            None => return r,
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

pub use crate::ports::object::ObjectLayer;

// GetObject - TODO(aead): This function just acts as an adapter for GetObject tests and benchmarks
// since the GetObject method of the ObjectLayer interface has been removed. Once, the
// tests are adjusted to use GetObjectNInfo this function can be removed.
pub async fn GetObject(ctx: &Context, api: &dyn ObjectLayer, bucket: &str, object: &str, startOffset: i64, length: i64, writer: &mut (dyn tokio::io::AsyncWrite + Unpin + Send), etag: &str, opts: ObjectOptions) -> Result<()> {
    let mut header = http::Header::default();
    if etag != "" {
        header.Set("ETag", etag);
    }
    let Range = Some(HTTPRangeSpec { Start: startOffset, End: startOffset + length, ..Default::default() });

    let mut reader = api.GetObjectNInfo(ctx, bucket, object, Range, header, opts).await?;
    // defer reader.Close()
    let mut buf = vec![0u8; 32 * 1024];
    let res: Result<()> = loop {
        match crate::vendor::io::Reader::Read(&mut reader, &mut buf).await {
            Ok(0) => break Ok(()),
            Ok(n) => {
                if let Err(e) = tokio::io::AsyncWriteExt::write_all(&mut *writer, &buf[..n]).await {
                    break Err(e.into());
                }
            }
            Err(e) => {
                if crate::vendor::io::IsEOF(&e) {
                    break Ok(());
                }
                break Err(e);
            }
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
    fn NewNSLock(&self, bucket: &str, objects: &[&str]) -> Arc<dyn RWLocker> {
        (**self).NewNSLock(bucket, objects)
    }
    fn NewObjectNSLock(&self, bucket: &str, object: &str) -> Arc<dyn RWLocker> {
        (**self).NewObjectNSLock(bucket, object)
    }
    async fn lockObjects(&self, ctx: &Context, reqs: &[objectLockRequest]) -> Result<(LockContext, Box<dyn FnOnce() + Send>)> {
        (**self).lockObjects(ctx, reqs).await
    }
    async fn prepareCopyObject(&self, ctx: &Context, srcBucket: &str, srcObject: &str, dstBucket: &str, dstObject: &str, srcInfo: ObjectInfo, srcOpts: ObjectOptions, dstOpts: ObjectOptions) -> Result<copyObjectPlan> {
        (**self).prepareCopyObject(ctx, srcBucket, srcObject, dstBucket, dstObject, srcInfo, srcOpts, dstOpts).await
    }
    async fn Shutdown(&self, ctx: &Context) -> Result<()> {
        (**self).Shutdown(ctx).await
    }
    async fn NSScanner(&self, ctx: &Context, updates: tokio::sync::mpsc::Sender<DataUsageInfo>, wantCycle: u32, scanMode: madmin::HealScanMode) -> Result<()> {
        (**self).NSScanner(ctx, updates, wantCycle, scanMode).await
    }
    fn BackendInfo(&self) -> madmin::BackendInfo {
        (**self).BackendInfo()
    }
    fn Legacy(&self) -> bool {
        (**self).Legacy()
    }
    async fn StorageInfo(&self, ctx: &Context, metrics: bool) -> StorageInfo {
        (**self).StorageInfo(ctx, metrics).await
    }
    async fn LocalStorageInfo(&self, ctx: &Context, metrics: bool) -> StorageInfo {
        (**self).LocalStorageInfo(ctx, metrics).await
    }
    async fn MakeBucket(&self, ctx: &Context, bucket: &str, opts: MakeBucketOptions) -> Result<()> {
        (**self).MakeBucket(ctx, bucket, opts).await
    }
    async fn GetBucketInfo(&self, ctx: &Context, bucket: &str, opts: BucketOptions) -> Result<BucketInfo> {
        (**self).GetBucketInfo(ctx, bucket, opts).await
    }
    async fn ListBuckets(&self, ctx: &Context, opts: BucketOptions) -> Result<Vec<BucketInfo>> {
        (**self).ListBuckets(ctx, opts).await
    }
    async fn DeleteBucket(&self, ctx: &Context, bucket: &str, opts: DeleteBucketOptions) -> Result<()> {
        (**self).DeleteBucket(ctx, bucket, opts).await
    }
    async fn ListObjects(&self, ctx: &Context, bucket: &str, prefix: &str, marker: &str, delimiter: &str, maxKeys: i32) -> Result<ListObjectsInfo> {
        (**self).ListObjects(ctx, bucket, prefix, marker, delimiter, maxKeys).await
    }
    async fn ListObjectsV2(&self, ctx: &Context, bucket: &str, prefix: &str, continuationToken: &str, delimiter: &str, maxKeys: i32, fetchOwner: bool, startAfter: &str) -> Result<ListObjectsV2Info> {
        (**self).ListObjectsV2(ctx, bucket, prefix, continuationToken, delimiter, maxKeys, fetchOwner, startAfter).await
    }
    async fn ListObjectVersions(&self, ctx: &Context, bucket: &str, prefix: &str, marker: &str, versionMarker: &str, delimiter: &str, maxKeys: i32) -> Result<ListObjectVersionsInfo> {
        (**self).ListObjectVersions(ctx, bucket, prefix, marker, versionMarker, delimiter, maxKeys).await
    }
    async fn Walk(&self, ctx: &Context, bucket: &str, prefix: &str, results: tokio::sync::mpsc::Sender<itemOrErr<ObjectInfo>>, opts: WalkOptions) -> Result<()> {
        (**self).Walk(ctx, bucket, prefix, results, opts).await
    }
    async fn GetObjectNInfo(&self, ctx: &Context, bucket: &str, object: &str, rs: Option<HTTPRangeSpec>, h: http::Header, opts: ObjectOptions) -> Result<GetObjectReader> {
        (**self).GetObjectNInfo(ctx, bucket, object, rs, h, opts).await
    }
    async fn GetObjectInfo(&self, ctx: &Context, bucket: &str, object: &str, opts: ObjectOptions) -> Result<ObjectInfo> {
        (**self).GetObjectInfo(ctx, bucket, object, opts).await
    }
    async fn PutObject(&self, ctx: &Context, bucket: &str, object: &str, data: PutObjReader, opts: ObjectOptions) -> Result<ObjectInfo> {
        (**self).PutObject(ctx, bucket, object, data, opts).await
    }
    async fn CopyObject(&self, ctx: &Context, srcBucket: &str, srcObject: &str, destBucket: &str, destObject: &str, srcInfo: ObjectInfo, srcOpts: ObjectOptions, dstOpts: ObjectOptions) -> Result<ObjectInfo> {
        (**self).CopyObject(ctx, srcBucket, srcObject, destBucket, destObject, srcInfo, srcOpts, dstOpts).await
    }
    async fn DeleteObject(&self, ctx: &Context, bucket: &str, object: &str, opts: ObjectOptions) -> Result<ObjectInfo> {
        (**self).DeleteObject(ctx, bucket, object, opts).await
    }
    async fn DeleteObjects(&self, ctx: &Context, bucket: &str, objects: Vec<ObjectToDelete>, opts: ObjectOptions) -> (Vec<DeletedObject>, Vec<Option<Error>>) {
        (**self).DeleteObjects(ctx, bucket, objects, opts).await
    }
    async fn TransitionObject(&self, ctx: &Context, bucket: &str, object: &str, opts: ObjectOptions) -> Result<()> {
        (**self).TransitionObject(ctx, bucket, object, opts).await
    }
    async fn RestoreTransitionedObject(&self, ctx: &Context, bucket: &str, object: &str, opts: ObjectOptions) -> Result<()> {
        (**self).RestoreTransitionedObject(ctx, bucket, object, opts).await
    }
    async fn restoreRequest(&self, ctx: &Context, bucket: &str, object: &str, opts: ObjectOptions, target: ObjectInfo) -> Result<restoreRequestStatus> {
        (**self).restoreRequest(ctx, bucket, object, opts, target).await
    }
    async fn ListMultipartUploads(&self, ctx: &Context, bucket: &str, prefix: &str, keyMarker: &str, uploadIDMarker: &str, delimiter: &str, maxUploads: i32) -> Result<ListMultipartsInfo> {
        (**self).ListMultipartUploads(ctx, bucket, prefix, keyMarker, uploadIDMarker, delimiter, maxUploads).await
    }
    async fn NewMultipartUpload(&self, ctx: &Context, bucket: &str, object: &str, opts: ObjectOptions) -> Result<NewMultipartUploadResult> {
        (**self).NewMultipartUpload(ctx, bucket, object, opts).await
    }
    async fn CopyObjectPart(&self, ctx: &Context, srcBucket: &str, srcObject: &str, destBucket: &str, destObject: &str, uploadID: &str, partID: i32, startOffset: i64, length: i64, srcInfo: ObjectInfo, srcOpts: ObjectOptions, dstOpts: ObjectOptions) -> Result<PartInfo> {
        (**self).CopyObjectPart(ctx, srcBucket, srcObject, destBucket, destObject, uploadID, partID, startOffset, length, srcInfo, srcOpts, dstOpts).await
    }
    async fn PutObjectPart(&self, ctx: &Context, bucket: &str, object: &str, uploadID: &str, partID: i32, data: PutObjReader, opts: ObjectOptions) -> Result<PartInfo> {
        (**self).PutObjectPart(ctx, bucket, object, uploadID, partID, data, opts).await
    }
    async fn GetMultipartInfo(&self, ctx: &Context, bucket: &str, object: &str, uploadID: &str, opts: ObjectOptions) -> Result<MultipartInfo> {
        (**self).GetMultipartInfo(ctx, bucket, object, uploadID, opts).await
    }
    async fn ListObjectParts(&self, ctx: &Context, bucket: &str, object: &str, uploadID: &str, partNumberMarker: i32, maxParts: i32, opts: ObjectOptions) -> Result<ListPartsInfo> {
        (**self).ListObjectParts(ctx, bucket, object, uploadID, partNumberMarker, maxParts, opts).await
    }
    async fn AbortMultipartUpload(&self, ctx: &Context, bucket: &str, object: &str, uploadID: &str, opts: ObjectOptions) -> Result<()> {
        (**self).AbortMultipartUpload(ctx, bucket, object, uploadID, opts).await
    }
    async fn CompleteMultipartUpload(&self, ctx: &Context, bucket: &str, object: &str, uploadID: &str, uploadedParts: Vec<CompletePart>, opts: ObjectOptions) -> Result<ObjectInfo> {
        (**self).CompleteMultipartUpload(ctx, bucket, object, uploadID, uploadedParts, opts).await
    }
    fn GetDisks(&self, poolIdx: i32, setIdx: i32) -> Result<Vec<Arc<dyn StorageAPI>>> {
        (**self).GetDisks(poolIdx, setIdx)
    }
    fn SetDriveCounts(&self) -> Vec<i32> {
        (**self).SetDriveCounts()
    }
    async fn HealFormat(&self, ctx: &Context, dryRun: bool) -> Result<madmin::HealResultItem> {
        (**self).HealFormat(ctx, dryRun).await
    }
    async fn HealBucket(&self, ctx: &Context, bucket: &str, opts: madmin::HealOpts) -> Result<madmin::HealResultItem> {
        (**self).HealBucket(ctx, bucket, opts).await
    }
    async fn HealObject(&self, ctx: &Context, bucket: &str, object: &str, versionID: &str, opts: madmin::HealOpts) -> Result<madmin::HealResultItem> {
        (**self).HealObject(ctx, bucket, object, versionID, opts).await
    }
    async fn HealObjects(&self, ctx: &Context, bucket: &str, prefix: &str, opts: madmin::HealOpts, f: HealObjectFn) -> Result<()> {
        (**self).HealObjects(ctx, bucket, prefix, opts, f).await
    }
    async fn CheckAbandonedParts(&self, ctx: &Context, bucket: &str, object: &str, opts: madmin::HealOpts) -> Result<()> {
        (**self).CheckAbandonedParts(ctx, bucket, object, opts).await
    }
    async fn Health(&self, ctx: &Context, opts: HealthOptions) -> HealthResult {
        (**self).Health(ctx, opts).await
    }
    async fn PutObjectMetadata(&self, ctx: &Context, bucket: &str, object: &str, opts: ObjectOptions) -> Result<ObjectInfo> {
        (**self).PutObjectMetadata(ctx, bucket, object, opts).await
    }
    async fn DecomTieredObject(&self, ctx: &Context, bucket: &str, object: &str, fi: FileInfo, opts: ObjectOptions) -> Result<()> {
        (**self).DecomTieredObject(ctx, bucket, object, fi, opts).await
    }
    async fn PutObjectTags(&self, ctx: &Context, bucket: &str, object: &str, tags: &str, opts: ObjectOptions) -> Result<ObjectInfo> {
        (**self).PutObjectTags(ctx, bucket, object, tags, opts).await
    }
    async fn GetObjectTags(&self, ctx: &Context, bucket: &str, object: &str, opts: ObjectOptions) -> Result<Option<tags::Tags>> {
        (**self).GetObjectTags(ctx, bucket, object, opts).await
    }
    async fn DeleteObjectTags(&self, ctx: &Context, bucket: &str, object: &str, opts: ObjectOptions) -> Result<ObjectInfo> {
        (**self).DeleteObjectTags(ctx, bucket, object, opts).await
    }
}

#[async_trait]
impl<T: ObjectLayer + ?Sized> ObjectLayer for &T {
    fn as_any(&self) -> &dyn std::any::Any {
        (**self).as_any()
    }
    fn NewNSLock(&self, bucket: &str, objects: &[&str]) -> Arc<dyn RWLocker> {
        (**self).NewNSLock(bucket, objects)
    }
    fn NewObjectNSLock(&self, bucket: &str, object: &str) -> Arc<dyn RWLocker> {
        (**self).NewObjectNSLock(bucket, object)
    }
    async fn lockObjects(&self, ctx: &Context, reqs: &[objectLockRequest]) -> Result<(LockContext, Box<dyn FnOnce() + Send>)> {
        (**self).lockObjects(ctx, reqs).await
    }
    async fn prepareCopyObject(&self, ctx: &Context, srcBucket: &str, srcObject: &str, dstBucket: &str, dstObject: &str, srcInfo: ObjectInfo, srcOpts: ObjectOptions, dstOpts: ObjectOptions) -> Result<copyObjectPlan> {
        (**self).prepareCopyObject(ctx, srcBucket, srcObject, dstBucket, dstObject, srcInfo, srcOpts, dstOpts).await
    }
    async fn Shutdown(&self, ctx: &Context) -> Result<()> {
        (**self).Shutdown(ctx).await
    }
    async fn NSScanner(&self, ctx: &Context, updates: tokio::sync::mpsc::Sender<DataUsageInfo>, wantCycle: u32, scanMode: madmin::HealScanMode) -> Result<()> {
        (**self).NSScanner(ctx, updates, wantCycle, scanMode).await
    }
    fn BackendInfo(&self) -> madmin::BackendInfo {
        (**self).BackendInfo()
    }
    fn Legacy(&self) -> bool {
        (**self).Legacy()
    }
    async fn StorageInfo(&self, ctx: &Context, metrics: bool) -> StorageInfo {
        (**self).StorageInfo(ctx, metrics).await
    }
    async fn LocalStorageInfo(&self, ctx: &Context, metrics: bool) -> StorageInfo {
        (**self).LocalStorageInfo(ctx, metrics).await
    }
    async fn MakeBucket(&self, ctx: &Context, bucket: &str, opts: MakeBucketOptions) -> Result<()> {
        (**self).MakeBucket(ctx, bucket, opts).await
    }
    async fn GetBucketInfo(&self, ctx: &Context, bucket: &str, opts: BucketOptions) -> Result<BucketInfo> {
        (**self).GetBucketInfo(ctx, bucket, opts).await
    }
    async fn ListBuckets(&self, ctx: &Context, opts: BucketOptions) -> Result<Vec<BucketInfo>> {
        (**self).ListBuckets(ctx, opts).await
    }
    async fn DeleteBucket(&self, ctx: &Context, bucket: &str, opts: DeleteBucketOptions) -> Result<()> {
        (**self).DeleteBucket(ctx, bucket, opts).await
    }
    async fn ListObjects(&self, ctx: &Context, bucket: &str, prefix: &str, marker: &str, delimiter: &str, maxKeys: i32) -> Result<ListObjectsInfo> {
        (**self).ListObjects(ctx, bucket, prefix, marker, delimiter, maxKeys).await
    }
    async fn ListObjectsV2(&self, ctx: &Context, bucket: &str, prefix: &str, continuationToken: &str, delimiter: &str, maxKeys: i32, fetchOwner: bool, startAfter: &str) -> Result<ListObjectsV2Info> {
        (**self).ListObjectsV2(ctx, bucket, prefix, continuationToken, delimiter, maxKeys, fetchOwner, startAfter).await
    }
    async fn ListObjectVersions(&self, ctx: &Context, bucket: &str, prefix: &str, marker: &str, versionMarker: &str, delimiter: &str, maxKeys: i32) -> Result<ListObjectVersionsInfo> {
        (**self).ListObjectVersions(ctx, bucket, prefix, marker, versionMarker, delimiter, maxKeys).await
    }
    async fn Walk(&self, ctx: &Context, bucket: &str, prefix: &str, results: tokio::sync::mpsc::Sender<itemOrErr<ObjectInfo>>, opts: WalkOptions) -> Result<()> {
        (**self).Walk(ctx, bucket, prefix, results, opts).await
    }
    async fn GetObjectNInfo(&self, ctx: &Context, bucket: &str, object: &str, rs: Option<HTTPRangeSpec>, h: http::Header, opts: ObjectOptions) -> Result<GetObjectReader> {
        (**self).GetObjectNInfo(ctx, bucket, object, rs, h, opts).await
    }
    async fn GetObjectInfo(&self, ctx: &Context, bucket: &str, object: &str, opts: ObjectOptions) -> Result<ObjectInfo> {
        (**self).GetObjectInfo(ctx, bucket, object, opts).await
    }
    async fn PutObject(&self, ctx: &Context, bucket: &str, object: &str, data: PutObjReader, opts: ObjectOptions) -> Result<ObjectInfo> {
        (**self).PutObject(ctx, bucket, object, data, opts).await
    }
    async fn CopyObject(&self, ctx: &Context, srcBucket: &str, srcObject: &str, destBucket: &str, destObject: &str, srcInfo: ObjectInfo, srcOpts: ObjectOptions, dstOpts: ObjectOptions) -> Result<ObjectInfo> {
        (**self).CopyObject(ctx, srcBucket, srcObject, destBucket, destObject, srcInfo, srcOpts, dstOpts).await
    }
    async fn DeleteObject(&self, ctx: &Context, bucket: &str, object: &str, opts: ObjectOptions) -> Result<ObjectInfo> {
        (**self).DeleteObject(ctx, bucket, object, opts).await
    }
    async fn DeleteObjects(&self, ctx: &Context, bucket: &str, objects: Vec<ObjectToDelete>, opts: ObjectOptions) -> (Vec<DeletedObject>, Vec<Option<Error>>) {
        (**self).DeleteObjects(ctx, bucket, objects, opts).await
    }
    async fn TransitionObject(&self, ctx: &Context, bucket: &str, object: &str, opts: ObjectOptions) -> Result<()> {
        (**self).TransitionObject(ctx, bucket, object, opts).await
    }
    async fn RestoreTransitionedObject(&self, ctx: &Context, bucket: &str, object: &str, opts: ObjectOptions) -> Result<()> {
        (**self).RestoreTransitionedObject(ctx, bucket, object, opts).await
    }
    async fn restoreRequest(&self, ctx: &Context, bucket: &str, object: &str, opts: ObjectOptions, target: ObjectInfo) -> Result<restoreRequestStatus> {
        (**self).restoreRequest(ctx, bucket, object, opts, target).await
    }
    async fn ListMultipartUploads(&self, ctx: &Context, bucket: &str, prefix: &str, keyMarker: &str, uploadIDMarker: &str, delimiter: &str, maxUploads: i32) -> Result<ListMultipartsInfo> {
        (**self).ListMultipartUploads(ctx, bucket, prefix, keyMarker, uploadIDMarker, delimiter, maxUploads).await
    }
    async fn NewMultipartUpload(&self, ctx: &Context, bucket: &str, object: &str, opts: ObjectOptions) -> Result<NewMultipartUploadResult> {
        (**self).NewMultipartUpload(ctx, bucket, object, opts).await
    }
    async fn CopyObjectPart(&self, ctx: &Context, srcBucket: &str, srcObject: &str, destBucket: &str, destObject: &str, uploadID: &str, partID: i32, startOffset: i64, length: i64, srcInfo: ObjectInfo, srcOpts: ObjectOptions, dstOpts: ObjectOptions) -> Result<PartInfo> {
        (**self).CopyObjectPart(ctx, srcBucket, srcObject, destBucket, destObject, uploadID, partID, startOffset, length, srcInfo, srcOpts, dstOpts).await
    }
    async fn PutObjectPart(&self, ctx: &Context, bucket: &str, object: &str, uploadID: &str, partID: i32, data: PutObjReader, opts: ObjectOptions) -> Result<PartInfo> {
        (**self).PutObjectPart(ctx, bucket, object, uploadID, partID, data, opts).await
    }
    async fn GetMultipartInfo(&self, ctx: &Context, bucket: &str, object: &str, uploadID: &str, opts: ObjectOptions) -> Result<MultipartInfo> {
        (**self).GetMultipartInfo(ctx, bucket, object, uploadID, opts).await
    }
    async fn ListObjectParts(&self, ctx: &Context, bucket: &str, object: &str, uploadID: &str, partNumberMarker: i32, maxParts: i32, opts: ObjectOptions) -> Result<ListPartsInfo> {
        (**self).ListObjectParts(ctx, bucket, object, uploadID, partNumberMarker, maxParts, opts).await
    }
    async fn AbortMultipartUpload(&self, ctx: &Context, bucket: &str, object: &str, uploadID: &str, opts: ObjectOptions) -> Result<()> {
        (**self).AbortMultipartUpload(ctx, bucket, object, uploadID, opts).await
    }
    async fn CompleteMultipartUpload(&self, ctx: &Context, bucket: &str, object: &str, uploadID: &str, uploadedParts: Vec<CompletePart>, opts: ObjectOptions) -> Result<ObjectInfo> {
        (**self).CompleteMultipartUpload(ctx, bucket, object, uploadID, uploadedParts, opts).await
    }
    fn GetDisks(&self, poolIdx: i32, setIdx: i32) -> Result<Vec<Arc<dyn StorageAPI>>> {
        (**self).GetDisks(poolIdx, setIdx)
    }
    fn SetDriveCounts(&self) -> Vec<i32> {
        (**self).SetDriveCounts()
    }
    async fn HealFormat(&self, ctx: &Context, dryRun: bool) -> Result<madmin::HealResultItem> {
        (**self).HealFormat(ctx, dryRun).await
    }
    async fn HealBucket(&self, ctx: &Context, bucket: &str, opts: madmin::HealOpts) -> Result<madmin::HealResultItem> {
        (**self).HealBucket(ctx, bucket, opts).await
    }
    async fn HealObject(&self, ctx: &Context, bucket: &str, object: &str, versionID: &str, opts: madmin::HealOpts) -> Result<madmin::HealResultItem> {
        (**self).HealObject(ctx, bucket, object, versionID, opts).await
    }
    async fn HealObjects(&self, ctx: &Context, bucket: &str, prefix: &str, opts: madmin::HealOpts, f: HealObjectFn) -> Result<()> {
        (**self).HealObjects(ctx, bucket, prefix, opts, f).await
    }
    async fn CheckAbandonedParts(&self, ctx: &Context, bucket: &str, object: &str, opts: madmin::HealOpts) -> Result<()> {
        (**self).CheckAbandonedParts(ctx, bucket, object, opts).await
    }
    async fn Health(&self, ctx: &Context, opts: HealthOptions) -> HealthResult {
        (**self).Health(ctx, opts).await
    }
    async fn PutObjectMetadata(&self, ctx: &Context, bucket: &str, object: &str, opts: ObjectOptions) -> Result<ObjectInfo> {
        (**self).PutObjectMetadata(ctx, bucket, object, opts).await
    }
    async fn DecomTieredObject(&self, ctx: &Context, bucket: &str, object: &str, fi: FileInfo, opts: ObjectOptions) -> Result<()> {
        (**self).DecomTieredObject(ctx, bucket, object, fi, opts).await
    }
    async fn PutObjectTags(&self, ctx: &Context, bucket: &str, object: &str, tags: &str, opts: ObjectOptions) -> Result<ObjectInfo> {
        (**self).PutObjectTags(ctx, bucket, object, tags, opts).await
    }
    async fn GetObjectTags(&self, ctx: &Context, bucket: &str, object: &str, opts: ObjectOptions) -> Result<Option<tags::Tags>> {
        (**self).GetObjectTags(ctx, bucket, object, opts).await
    }
    async fn DeleteObjectTags(&self, ctx: &Context, bucket: &str, object: &str, opts: ObjectOptions) -> Result<ObjectInfo> {
        (**self).DeleteObjectTags(ctx, bucket, object, opts).await
    }
}
