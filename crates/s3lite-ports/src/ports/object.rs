//! Object-layer port. Replaces Go `ObjectLayer` (cmd/object-api-interface.go).
use crate::cmd::engine_vocab::restoreRequestStatus;
use crate::cmd::object_api_interface::{
    BucketOptions, DeleteBucketOptions, MakeBucketOptions, ObjectOptions, WalkOptions,
};
use crate::ports::locking::RWLocker;
use crate::ports::storage::StorageAPI;
use s3lite_kernel::domain::kernel::miscutil::itemOrErr;
use s3lite_types::cmd::{
    BucketInfo, CompletePart, DataUsageInfo, FileInfo, HTTPRangeSpec, ListMultipartsInfo, ListObjectVersionsInfo,
    ListObjectsInfo, ListObjectsV2Info, ListPartsInfo, MultipartInfo, NewMultipartUploadResult, ObjectInfo, PartInfo,
    StorageInfo,
};
use s3lite_types::reloc::erasure::{copyObjectPlan, objectLockRequest, HealObjectFn, HealthOptions, HealthResult};
use s3lite_types::reloc::locking::LockContext;
use s3lite_types::reloc::readers::{GetObjectReader, PutObjReader};
use s3lite_types::reloc::usage::{DeletedObject, ObjectToDelete};
use crate::admin_types;
use crate::s3_client::pkg::tags;
use crate::prelude::*;
use s3lite_ctx::Ctx;
use crate::vendor::net_http as http;
use async_trait::async_trait;
use chrono::{DateTime, Utc};
use futures::future::BoxFuture;

// ObjectRef addresses an object by bucket and key.
#[derive(Clone, Copy, Debug)]
pub struct ObjectRef<'a> {
    pub bucket: &'a str,
    pub object: &'a str,
}

impl<'a> ObjectRef<'a> {
    pub fn new(bucket: &'a str, object: &'a str) -> Self {
        ObjectRef { bucket, object }
    }
}

// BucketPrefix addresses the objects of a bucket under a key prefix.
#[derive(Clone, Copy, Debug)]
pub struct BucketPrefix<'a> {
    pub bucket: &'a str,
    pub prefix: &'a str,
}

impl<'a> BucketPrefix<'a> {
    pub fn new(bucket: &'a str, prefix: &'a str) -> Self {
        BucketPrefix { bucket, prefix }
    }
}

// UploadRef addresses a multipart upload of an object.
#[derive(Clone, Copy, Debug)]
pub struct UploadRef<'a> {
    pub bucket: &'a str,
    pub object: &'a str,
    pub uploadID: &'a str,
}

impl<'a> UploadRef<'a> {
    pub fn new(bucket: &'a str, object: &'a str, uploadID: &'a str) -> Self {
        UploadRef {
            bucket,
            object,
            uploadID,
        }
    }
}

// PartRef addresses one part of a multipart upload.
#[derive(Clone, Copy, Debug)]
pub struct PartRef<'a> {
    pub upload: UploadRef<'a>,
    pub partID: i32,
}

// PartsPage selects a page of the parts listing of an upload.
#[derive(Clone, Copy, Debug)]
pub struct PartsPage {
    pub partNumberMarker: i32,
    pub maxParts: i32,
}

// CopySpec describes a server side copy: source and destination object with their options.
pub struct CopySpec<'a> {
    pub srcBucket: &'a str,
    pub srcObject: &'a str,
    pub dstBucket: &'a str,
    pub dstObject: &'a str,
    pub srcInfo: ObjectInfo,
    pub srcOpts: ObjectOptions,
    pub dstOpts: ObjectOptions,
}

// CopyPartSpec describes a server side copy of a byte range into a part of a multipart upload.
pub struct CopyPartSpec<'a> {
    pub copy: CopySpec<'a>,
    pub uploadID: &'a str,
    pub partID: i32,
    pub startOffset: i64,
    pub length: i64,
}

// ReadRequest carries the range and the request headers of an object read.
pub struct ReadRequest {
    pub rs: Option<HTTPRangeSpec>,
    pub h: http::Header,
}

// ListObjectsArgs - arguments of the V1 listing.
#[derive(Clone, Copy, Debug)]
pub struct ListObjectsArgs<'a> {
    pub bucket: &'a str,
    pub prefix: &'a str,
    pub marker: &'a str,
    pub delimiter: &'a str,
    pub maxKeys: i32,
}

// ListObjectsV2Args - arguments of the V2 listing.
#[derive(Clone, Copy, Debug)]
pub struct ListObjectsV2Args<'a> {
    pub bucket: &'a str,
    pub prefix: &'a str,
    pub continuationToken: &'a str,
    pub delimiter: &'a str,
    pub maxKeys: i32,
    pub fetchOwner: bool,
    pub startAfter: &'a str,
}

// ListVersionsArgs - arguments of the versions listing.
#[derive(Clone, Copy, Debug)]
pub struct ListVersionsArgs<'a> {
    pub bucket: &'a str,
    pub prefix: &'a str,
    pub marker: &'a str,
    pub versionMarker: &'a str,
    pub delimiter: &'a str,
    pub maxKeys: i32,
}

// ListUploadsArgs - arguments of the multipart uploads listing.
#[derive(Clone, Copy, Debug)]
pub struct ListUploadsArgs<'a> {
    pub bucket: &'a str,
    pub prefix: &'a str,
    pub keyMarker: &'a str,
    pub uploadIDMarker: &'a str,
    pub delimiter: &'a str,
    pub maxUploads: i32,
}

// ObjectLayer implements primitives for object API layer.
#[async_trait]
pub trait ObjectLayer: Send + Sync {
    // TODO(port): not in Go; needed for `objAPI.(*erasureServerPools)` type assertions
    fn as_any(&self) -> &dyn std::any::Any;

    // The system directory of this deployment (the volume that holds format.json, config, buckets, multipart, tmp).
    fn sys_dirs(&self) -> &s3lite_kernel::domain::kernel::sysdirs::SysDirs;

    // Locking operations on object.
    // NewNSLock locks names in one stable domain. It is for names that are
    // not objects, such as bucket and IAM metadata locks.
    fn NewNSLock(&self, bucket: &str, objects: &[&str]) -> Arc<dyn RWLocker>;
    // NewObjectNSLock locks one object in the lock domain of its writes.
    fn NewObjectNSLock(&self, bucket: &str, object: &str) -> Arc<dyn RWLocker>;
    // lockObjects locks several objects together, see erasureServerPools.
    async fn lockObjects(
        &self,
        ctx: &Ctx,
        reqs: &[objectLockRequest],
    ) -> Result<(LockContext, Box<dyn FnOnce() + Send>)>;
    async fn prepareCopyObject(&self, ctx: &Ctx, spec: CopySpec<'_>) -> Result<copyObjectPlan>;

    // Storage operations.
    async fn Shutdown(&self, ctx: &Ctx) -> Result<()>;
    async fn NSScanner(
        &self,
        ctx: &Ctx,
        updates: tokio::sync::mpsc::Sender<DataUsageInfo>,
        wantCycle: u32,
        scanMode: admin_types::HealScanMode,
    ) -> Result<()>;
    fn BackendInfo(&self) -> admin_types::BackendInfo;
    // Only returns true for deployments which use CRCMOD as its object distribution algorithm.
    fn Legacy(&self) -> bool;
    async fn StorageInfo(&self, ctx: &Ctx, metrics: bool) -> StorageInfo;
    async fn LocalStorageInfo(&self, ctx: &Ctx, metrics: bool) -> StorageInfo;

    // Bucket operations.
    async fn MakeBucket(&self, ctx: &Ctx, bucket: &str, opts: MakeBucketOptions) -> Result<()>;
    async fn GetBucketInfo(&self, ctx: &Ctx, bucket: &str, opts: BucketOptions) -> Result<BucketInfo>;
    async fn ListBuckets(&self, ctx: &Ctx, opts: BucketOptions) -> Result<Vec<BucketInfo>>;
    async fn DeleteBucket(&self, ctx: &Ctx, bucket: &str, opts: DeleteBucketOptions) -> Result<()>;
    async fn ListObjects(&self, ctx: &Ctx, args: ListObjectsArgs<'_>) -> Result<ListObjectsInfo>;
    async fn ListObjectsV2(&self, ctx: &Ctx, args: ListObjectsV2Args<'_>) -> Result<ListObjectsV2Info>;
    async fn ListObjectVersions(&self, ctx: &Ctx, args: ListVersionsArgs<'_>) -> Result<ListObjectVersionsInfo>;
    // Walk lists all objects including versions, delete markers.
    async fn Walk(
        &self,
        ctx: &Ctx,
        scope: BucketPrefix<'_>,
        results: tokio::sync::mpsc::Sender<itemOrErr<ObjectInfo>>,
        opts: WalkOptions,
    ) -> Result<()>;

    // Object operations.

    // GetObjectNInfo returns a GetObjectReader that satisfies the
    // ReadCloser interface. The Close method runs any cleanup
    // functions, so it must always be called after reading till EOF
    //
    // IMPORTANTLY, when implementations return err != nil, this
    // function MUST NOT return a non-nil ReadCloser.
    async fn GetObjectNInfo(
        &self,
        ctx: &Ctx,
        obj: ObjectRef<'_>,
        req: ReadRequest,
        opts: ObjectOptions,
    ) -> Result<GetObjectReader>;
    async fn GetObjectInfo(&self, ctx: &Ctx, bucket: &str, object: &str, opts: ObjectOptions)
        -> Result<ObjectInfo>;
    async fn PutObject(
        &self,
        ctx: &Ctx,
        obj: ObjectRef<'_>,
        data: PutObjReader,
        opts: ObjectOptions,
    ) -> Result<ObjectInfo>;
    async fn CopyObject(&self, ctx: &Ctx, spec: CopySpec<'_>) -> Result<ObjectInfo>;
    async fn DeleteObject(&self, ctx: &Ctx, bucket: &str, object: &str, opts: ObjectOptions) -> Result<ObjectInfo>;
    async fn DeleteObjects(
        &self,
        ctx: &Ctx,
        bucket: &str,
        objects: Vec<ObjectToDelete>,
        opts: ObjectOptions,
    ) -> (Vec<DeletedObject>, Vec<Option<Error>>);
    async fn TransitionObject(&self, ctx: &Ctx, bucket: &str, object: &str, opts: ObjectOptions) -> Result<()>;
    async fn RestoreTransitionedObject(
        &self,
        ctx: &Ctx,
        bucket: &str,
        object: &str,
        opts: ObjectOptions,
    ) -> Result<()>;
    // restoreRequest records a POST restore on a version, see erasureServerPools.
    async fn restoreRequest(
        &self,
        ctx: &Ctx,
        obj: ObjectRef<'_>,
        opts: ObjectOptions,
        target: ObjectInfo,
    ) -> Result<restoreRequestStatus>;

    // Multipart operations.
    async fn ListMultipartUploads(&self, ctx: &Ctx, args: ListUploadsArgs<'_>) -> Result<ListMultipartsInfo>;
    async fn NewMultipartUpload(
        &self,
        ctx: &Ctx,
        bucket: &str,
        object: &str,
        opts: ObjectOptions,
    ) -> Result<NewMultipartUploadResult>;
    async fn CopyObjectPart(&self, ctx: &Ctx, spec: CopyPartSpec<'_>) -> Result<PartInfo>;
    async fn PutObjectPart(
        &self,
        ctx: &Ctx,
        part: PartRef<'_>,
        data: PutObjReader,
        opts: ObjectOptions,
    ) -> Result<PartInfo>;
    async fn GetMultipartInfo(
        &self,
        ctx: &Ctx,
        upload: UploadRef<'_>,
        opts: ObjectOptions,
    ) -> Result<MultipartInfo>;
    async fn ListObjectParts(
        &self,
        ctx: &Ctx,
        upload: UploadRef<'_>,
        page: PartsPage,
        opts: ObjectOptions,
    ) -> Result<ListPartsInfo>;
    async fn AbortMultipartUpload(&self, ctx: &Ctx, upload: UploadRef<'_>, opts: ObjectOptions) -> Result<()>;
    async fn CompleteMultipartUpload(
        &self,
        ctx: &Ctx,
        upload: UploadRef<'_>,
        uploadedParts: Vec<CompletePart>,
        opts: ObjectOptions,
    ) -> Result<ObjectInfo>;

    // return the disks belonging to pool and set.
    fn GetDisks(&self, poolIdx: i32, setIdx: i32) -> Result<Vec<Arc<dyn StorageAPI>>>;
    fn SetDriveCounts(&self) -> Vec<i32>; // list of erasure stripe size for each pool in order.

    // Healing operations.
    async fn HealFormat(&self, ctx: &Ctx, dryRun: bool) -> Result<admin_types::HealResultItem>;
    async fn HealBucket(&self, ctx: &Ctx, bucket: &str, opts: admin_types::HealOpts) -> Result<admin_types::HealResultItem>;
    async fn HealObject(
        &self,
        ctx: &Ctx,
        obj: ObjectRef<'_>,
        versionID: &str,
        opts: admin_types::HealOpts,
    ) -> (admin_types::HealResultItem, Option<Error>); // like Go, the result accompanies a failure (bucket/object of the item)
    async fn HealObjects(
        &self,
        ctx: &Ctx,
        scope: BucketPrefix<'_>,
        opts: admin_types::HealOpts,
        f: HealObjectFn,
    ) -> Result<()>;
    async fn CheckAbandonedParts(
        &self,
        ctx: &Ctx,
        bucket: &str,
        object: &str,
        opts: admin_types::HealOpts,
    ) -> Result<()>;

    // Returns health of the backend
    async fn Health(&self, ctx: &Ctx, opts: HealthOptions) -> HealthResult;

    // Metadata operations
    async fn PutObjectMetadata(
        &self,
        ctx: &Ctx,
        bucket: &str,
        object: &str,
        opts: ObjectOptions,
    ) -> Result<ObjectInfo>;
    async fn DecomTieredObject(
        &self,
        ctx: &Ctx,
        obj: ObjectRef<'_>,
        fi: FileInfo,
        opts: ObjectOptions,
    ) -> Result<()>;

    // ObjectTagging operations
    async fn PutObjectTags(
        &self,
        ctx: &Ctx,
        obj: ObjectRef<'_>,
        tags: &str,
        opts: ObjectOptions,
    ) -> Result<ObjectInfo>;
    async fn GetObjectTags(
        &self,
        ctx: &Ctx,
        bucket: &str,
        object: &str,
        opts: ObjectOptions,
    ) -> Result<Option<tags::Tags>>;
    async fn DeleteObjectTags(
        &self,
        ctx: &Ctx,
        bucket: &str,
        object: &str,
        opts: ObjectOptions,
    ) -> Result<ObjectInfo>;
}
