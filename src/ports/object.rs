//! Object-layer port. Replaces Go `ObjectLayer` (cmd/object-api-interface.go).
use crate::cmd::*;
use crate::prelude::*;
use async_trait::async_trait;
use chrono::{DateTime, Utc};
use futures::future::BoxFuture;
use crate::madmin;
use crate::minio_go::pkg::tags;
use crate::vendor::context::{self, Context};
use crate::vendor::net_http as http;

// ObjectLayer implements primitives for object API layer.
#[async_trait]
pub trait ObjectLayer: Send + Sync {
    // TODO(port): not in Go; needed for `objAPI.(*erasureServerPools)` type assertions
    fn as_any(&self) -> &dyn std::any::Any;

    // Locking operations on object.
    // NewNSLock locks names in one stable domain. It is for names that are
    // not objects, such as bucket and IAM metadata locks.
    fn NewNSLock(&self, bucket: &str, objects: &[&str]) -> Arc<dyn RWLocker>;
    // NewObjectNSLock locks one object in the lock domain of its writes.
    fn NewObjectNSLock(&self, bucket: &str, object: &str) -> Arc<dyn RWLocker>;
    // lockObjects locks several objects together, see erasureServerPools.
    async fn lockObjects(&self, ctx: &Context, reqs: &[objectLockRequest]) -> Result<(LockContext, Box<dyn FnOnce() + Send>)>;
    async fn prepareCopyObject(&self, ctx: &Context, srcBucket: &str, srcObject: &str, dstBucket: &str, dstObject: &str, srcInfo: ObjectInfo, srcOpts: ObjectOptions, dstOpts: ObjectOptions) -> Result<copyObjectPlan>;

    // Storage operations.
    async fn Shutdown(&self, ctx: &Context) -> Result<()>;
    async fn NSScanner(&self, ctx: &Context, updates: tokio::sync::mpsc::Sender<DataUsageInfo>, wantCycle: u32, scanMode: madmin::HealScanMode) -> Result<()>;
    fn BackendInfo(&self) -> madmin::BackendInfo;
    fn Legacy(&self) -> bool; // Only returns true for deployments which use CRCMOD as its object distribution algorithm.
    async fn StorageInfo(&self, ctx: &Context, metrics: bool) -> StorageInfo;
    async fn LocalStorageInfo(&self, ctx: &Context, metrics: bool) -> StorageInfo;

    // Bucket operations.
    async fn MakeBucket(&self, ctx: &Context, bucket: &str, opts: MakeBucketOptions) -> Result<()>;
    async fn GetBucketInfo(&self, ctx: &Context, bucket: &str, opts: BucketOptions) -> Result<BucketInfo>;
    async fn ListBuckets(&self, ctx: &Context, opts: BucketOptions) -> Result<Vec<BucketInfo>>;
    async fn DeleteBucket(&self, ctx: &Context, bucket: &str, opts: DeleteBucketOptions) -> Result<()>;
    async fn ListObjects(&self, ctx: &Context, bucket: &str, prefix: &str, marker: &str, delimiter: &str, maxKeys: i32) -> Result<ListObjectsInfo>;
    async fn ListObjectsV2(&self, ctx: &Context, bucket: &str, prefix: &str, continuationToken: &str, delimiter: &str, maxKeys: i32, fetchOwner: bool, startAfter: &str) -> Result<ListObjectsV2Info>;
    async fn ListObjectVersions(&self, ctx: &Context, bucket: &str, prefix: &str, marker: &str, versionMarker: &str, delimiter: &str, maxKeys: i32) -> Result<ListObjectVersionsInfo>;
    // Walk lists all objects including versions, delete markers.
    async fn Walk(&self, ctx: &Context, bucket: &str, prefix: &str, results: tokio::sync::mpsc::Sender<itemOrErr<ObjectInfo>>, opts: WalkOptions) -> Result<()>;

    // Object operations.

    // GetObjectNInfo returns a GetObjectReader that satisfies the
    // ReadCloser interface. The Close method runs any cleanup
    // functions, so it must always be called after reading till EOF
    //
    // IMPORTANTLY, when implementations return err != nil, this
    // function MUST NOT return a non-nil ReadCloser.
    async fn GetObjectNInfo(&self, ctx: &Context, bucket: &str, object: &str, rs: Option<HTTPRangeSpec>, h: http::Header, opts: ObjectOptions) -> Result<GetObjectReader>;
    async fn GetObjectInfo(&self, ctx: &Context, bucket: &str, object: &str, opts: ObjectOptions) -> Result<ObjectInfo>;
    async fn PutObject(&self, ctx: &Context, bucket: &str, object: &str, data: PutObjReader, opts: ObjectOptions) -> Result<ObjectInfo>;
    async fn CopyObject(&self, ctx: &Context, srcBucket: &str, srcObject: &str, destBucket: &str, destObject: &str, srcInfo: ObjectInfo, srcOpts: ObjectOptions, dstOpts: ObjectOptions) -> Result<ObjectInfo>;
    async fn DeleteObject(&self, ctx: &Context, bucket: &str, object: &str, opts: ObjectOptions) -> Result<ObjectInfo>;
    async fn DeleteObjects(&self, ctx: &Context, bucket: &str, objects: Vec<ObjectToDelete>, opts: ObjectOptions) -> (Vec<DeletedObject>, Vec<Option<Error>>);
    async fn TransitionObject(&self, ctx: &Context, bucket: &str, object: &str, opts: ObjectOptions) -> Result<()>;
    async fn RestoreTransitionedObject(&self, ctx: &Context, bucket: &str, object: &str, opts: ObjectOptions) -> Result<()>;
    // restoreRequest records a POST restore on a version, see erasureServerPools.
    async fn restoreRequest(&self, ctx: &Context, bucket: &str, object: &str, opts: ObjectOptions, target: ObjectInfo) -> Result<restoreRequestStatus>;

    // Multipart operations.
    async fn ListMultipartUploads(&self, ctx: &Context, bucket: &str, prefix: &str, keyMarker: &str, uploadIDMarker: &str, delimiter: &str, maxUploads: i32) -> Result<ListMultipartsInfo>;
    async fn NewMultipartUpload(&self, ctx: &Context, bucket: &str, object: &str, opts: ObjectOptions) -> Result<NewMultipartUploadResult>;
    async fn CopyObjectPart(&self, ctx: &Context, srcBucket: &str, srcObject: &str, destBucket: &str, destObject: &str, uploadID: &str, partID: i32,
        startOffset: i64, length: i64, srcInfo: ObjectInfo, srcOpts: ObjectOptions, dstOpts: ObjectOptions) -> Result<PartInfo>;
    async fn PutObjectPart(&self, ctx: &Context, bucket: &str, object: &str, uploadID: &str, partID: i32, data: PutObjReader, opts: ObjectOptions) -> Result<PartInfo>;
    async fn GetMultipartInfo(&self, ctx: &Context, bucket: &str, object: &str, uploadID: &str, opts: ObjectOptions) -> Result<MultipartInfo>;
    async fn ListObjectParts(&self, ctx: &Context, bucket: &str, object: &str, uploadID: &str, partNumberMarker: i32, maxParts: i32, opts: ObjectOptions) -> Result<ListPartsInfo>;
    async fn AbortMultipartUpload(&self, ctx: &Context, bucket: &str, object: &str, uploadID: &str, opts: ObjectOptions) -> Result<()>;
    async fn CompleteMultipartUpload(&self, ctx: &Context, bucket: &str, object: &str, uploadID: &str, uploadedParts: Vec<CompletePart>, opts: ObjectOptions) -> Result<ObjectInfo>;

    fn GetDisks(&self, poolIdx: i32, setIdx: i32) -> Result<Vec<Arc<dyn StorageAPI>>>; // return the disks belonging to pool and set.
    fn SetDriveCounts(&self) -> Vec<i32>; // list of erasure stripe size for each pool in order.

    // Healing operations.
    async fn HealFormat(&self, ctx: &Context, dryRun: bool) -> Result<madmin::HealResultItem>;
    async fn HealBucket(&self, ctx: &Context, bucket: &str, opts: madmin::HealOpts) -> Result<madmin::HealResultItem>;
    async fn HealObject(&self, ctx: &Context, bucket: &str, object: &str, versionID: &str, opts: madmin::HealOpts) -> Result<madmin::HealResultItem>;
    async fn HealObjects(&self, ctx: &Context, bucket: &str, prefix: &str, opts: madmin::HealOpts, f: HealObjectFn) -> Result<()>;
    async fn CheckAbandonedParts(&self, ctx: &Context, bucket: &str, object: &str, opts: madmin::HealOpts) -> Result<()>;

    // Returns health of the backend
    async fn Health(&self, ctx: &Context, opts: HealthOptions) -> HealthResult;

    // Metadata operations
    async fn PutObjectMetadata(&self, ctx: &Context, bucket: &str, object: &str, opts: ObjectOptions) -> Result<ObjectInfo>;
    async fn DecomTieredObject(&self, ctx: &Context, bucket: &str, object: &str, fi: FileInfo, opts: ObjectOptions) -> Result<()>;

    // ObjectTagging operations
    async fn PutObjectTags(&self, ctx: &Context, bucket: &str, object: &str, tags: &str, opts: ObjectOptions) -> Result<ObjectInfo>;
    async fn GetObjectTags(&self, ctx: &Context, bucket: &str, object: &str, opts: ObjectOptions) -> Result<Option<tags::Tags>>;
    async fn DeleteObjectTags(&self, ctx: &Context, bucket: &str, object: &str, opts: ObjectOptions) -> Result<ObjectInfo>;
}
