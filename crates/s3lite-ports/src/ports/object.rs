//! Object-layer port. Replaces Go `ObjectLayer` (cmd/object-api-interface.go).
use crate::cmd::engine_vocab::RestoreRequestStatus;
use crate::cmd::object_api_interface::{
    BucketOptions, DeleteBucketOptions, MakeBucketOptions, ObjectOptions, WalkOptions,
};
use crate::ports::locking::RWLocker;
use crate::ports::storage::StorageAPI;
use s3lite_kernel::domain::kernel::miscutil::ItemOrErr;
use s3lite_types::cmd::{
    BucketInfo, CompletePart, DataUsageInfo, FileInfo, HTTPRangeSpec, ListMultipartsInfo, ListObjectVersionsInfo,
    ListObjectsInfo, ListObjectsV2Info, ListPartsInfo, MultipartInfo, NewMultipartUploadResult, ObjectInfo, PartInfo,
    StorageInfo,
};
use s3lite_types::reloc::erasure::{CopyObjectPlan, ObjectLockRequest, HealObjectFn, HealthOptions, HealthResult};
use s3lite_types::reloc::locking::LockContext;
use s3lite_types::reloc::readers::{GetObjectReader, PutObjReader};
use s3lite_types::reloc::usage::{DeletedObject, ObjectToDelete};
use crate::admin_types;
use crate::s3_client::pkg::tags;
use crate::prelude::{Error, Result};
use std::sync::Arc;
use base64::Engine as _;
use s3lite_crypto::internal::crypto::Type as _;
use s3lite_hash::internal::hash::ReaderPtr as _;
use s3lite_logger::internal::logger::ReqInfoPtr as _;
use s3lite_logger::internal::store::Store as _;
use s3lite_ctx::Ctx;
use async_trait::async_trait;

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
    pub upload_id: &'a str,
}

impl<'a> UploadRef<'a> {
    pub fn new(bucket: &'a str, object: &'a str, upload_id: &'a str) -> Self {
        UploadRef {
            bucket,
            object,
            upload_id,
        }
    }
}

// PartRef addresses one part of a multipart upload.
#[derive(Clone, Copy, Debug)]
pub struct PartRef<'a> {
    pub upload: UploadRef<'a>,
    pub part_id: i32,
}

// PartsPage selects a page of the parts listing of an upload.
#[derive(Clone, Copy, Debug)]
pub struct PartsPage {
    pub part_number_marker: i32,
    pub max_parts: i32,
}

// CopySpec describes a server side copy: source and destination object with their options.
pub struct CopySpec<'a> {
    pub src_bucket: &'a str,
    pub src_object: &'a str,
    pub dst_bucket: &'a str,
    pub dst_object: &'a str,
    pub src_info: ObjectInfo,
    pub src_opts: ObjectOptions,
    pub dst_opts: ObjectOptions,
}

// CopyPartSpec describes a server side copy of a byte range into a part of a multipart upload.
pub struct CopyPartSpec<'a> {
    pub copy: CopySpec<'a>,
    pub upload_id: &'a str,
    pub part_id: i32,
    pub start_offset: i64,
    pub length: i64,
}

// ReadRequest carries the range and the request headers of an object read.
pub struct ReadRequest {
    pub rs: Option<HTTPRangeSpec>,
    pub headers: ::http::HeaderMap,
}

// ListObjectsArgs - arguments of the V1 listing.
#[derive(Clone, Copy, Debug)]
pub struct ListObjectsArgs<'a> {
    pub bucket: &'a str,
    pub prefix: &'a str,
    pub marker: &'a str,
    pub delimiter: &'a str,
    pub max_keys: i32,
}

// ListObjectsV2Args - arguments of the V2 listing.
#[derive(Clone, Copy, Debug)]
pub struct ListObjectsV2Args<'a> {
    pub bucket: &'a str,
    pub prefix: &'a str,
    pub continuation_token: &'a str,
    pub delimiter: &'a str,
    pub max_keys: i32,
    pub fetch_owner: bool,
    pub start_after: &'a str,
}

// ListVersionsArgs - arguments of the versions listing.
#[derive(Clone, Copy, Debug)]
pub struct ListVersionsArgs<'a> {
    pub bucket: &'a str,
    pub prefix: &'a str,
    pub marker: &'a str,
    pub version_marker: &'a str,
    pub delimiter: &'a str,
    pub max_keys: i32,
}

// ListUploadsArgs - arguments of the multipart uploads listing.
#[derive(Clone, Copy, Debug)]
pub struct ListUploadsArgs<'a> {
    pub bucket: &'a str,
    pub prefix: &'a str,
    pub key_marker: &'a str,
    pub upload_id_marker: &'a str,
    pub delimiter: &'a str,
    pub max_uploads: i32,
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
    fn new_ns_lock(&self, bucket: &str, objects: &[&str]) -> Arc<dyn RWLocker>;
    // NewObjectNSLock locks one object in the lock domain of its writes.
    fn new_object_ns_lock(&self, bucket: &str, object: &str) -> Arc<dyn RWLocker>;
    // lockObjects locks several objects together, see erasureServerPools.
    async fn lock_objects(
        &self,
        ctx: &Ctx,
        reqs: &[ObjectLockRequest],
    ) -> Result<(LockContext, Box<dyn FnOnce() + Send>)>;
    async fn prepare_copy_object(&self, ctx: &Ctx, spec: CopySpec<'_>) -> Result<CopyObjectPlan>;

    // Storage operations.
    async fn shutdown(&self, ctx: &Ctx) -> Result<()>;
    async fn ns_scanner(
        &self,
        ctx: &Ctx,
        updates: tokio::sync::mpsc::Sender<DataUsageInfo>,
        want_cycle: u32,
        scan_mode: admin_types::HealScanMode,
    ) -> Result<()>;
    fn backend_info(&self) -> admin_types::BackendInfo;
    // Only returns true for deployments which use CRCMOD as its object distribution algorithm.
    fn legacy(&self) -> bool;
    async fn storage_info(&self, ctx: &Ctx, metrics: bool) -> StorageInfo;
    async fn local_storage_info(&self, ctx: &Ctx, metrics: bool) -> StorageInfo;

    // Bucket operations.
    async fn make_bucket(&self, ctx: &Ctx, bucket: &str, options: MakeBucketOptions) -> Result<()>;
    async fn get_bucket_info(&self, ctx: &Ctx, bucket: &str, options: BucketOptions) -> Result<BucketInfo>;
    async fn list_buckets(&self, ctx: &Ctx, options: BucketOptions) -> Result<Vec<BucketInfo>>;
    async fn delete_bucket(&self, ctx: &Ctx, bucket: &str, options: DeleteBucketOptions) -> Result<()>;
    async fn list_objects(&self, ctx: &Ctx, args: ListObjectsArgs<'_>) -> Result<ListObjectsInfo>;
    async fn list_objects_v2(&self, ctx: &Ctx, args: ListObjectsV2Args<'_>) -> Result<ListObjectsV2Info>;
    async fn list_object_versions(&self, ctx: &Ctx, args: ListVersionsArgs<'_>) -> Result<ListObjectVersionsInfo>;
    // Walk lists all objects including versions, delete markers.
    async fn walk(
        &self,
        ctx: &Ctx,
        scope: BucketPrefix<'_>,
        results: tokio::sync::mpsc::Sender<ItemOrErr<ObjectInfo>>,
        options: WalkOptions,
    ) -> Result<()>;

    // Object operations.

    // GetObjectNInfo returns a GetObjectReader that satisfies the
    // ReadCloser interface. The Close method runs any cleanup
    // functions, so it must always be called after reading till EOF
    //
    // IMPORTANTLY, when implementations return err != nil, this
    // function MUST NOT return a non-nil ReadCloser.
    async fn get_object_n_info(
        &self,
        ctx: &Ctx,
        object: ObjectRef<'_>,
        request: ReadRequest,
        options: ObjectOptions,
    ) -> Result<GetObjectReader>;
    async fn get_object_info(&self, ctx: &Ctx, bucket: &str, object: &str, options: ObjectOptions)
        -> Result<ObjectInfo>;
    async fn put_object(
        &self,
        ctx: &Ctx,
        object: ObjectRef<'_>,
        data: PutObjReader,
        options: ObjectOptions,
    ) -> Result<ObjectInfo>;
    async fn copy_object(&self, ctx: &Ctx, spec: CopySpec<'_>) -> Result<ObjectInfo>;
    async fn delete_object(&self, ctx: &Ctx, bucket: &str, object: &str, options: ObjectOptions) -> Result<ObjectInfo>;
    async fn delete_objects(
        &self,
        ctx: &Ctx,
        bucket: &str,
        objects: Vec<ObjectToDelete>,
        options: ObjectOptions,
    ) -> (Vec<DeletedObject>, Vec<Option<Error>>);
    async fn transition_object(&self, ctx: &Ctx, bucket: &str, object: &str, options: ObjectOptions) -> Result<()>;
    async fn restore_transitioned_object(
        &self,
        ctx: &Ctx,
        bucket: &str,
        object: &str,
        options: ObjectOptions,
    ) -> Result<()>;
    // restoreRequest records a POST restore on a version, see erasureServerPools.
    async fn restore_request(
        &self,
        ctx: &Ctx,
        object: ObjectRef<'_>,
        options: ObjectOptions,
        target: ObjectInfo,
    ) -> Result<RestoreRequestStatus>;

    // Multipart operations.
    async fn list_multipart_uploads(&self, ctx: &Ctx, args: ListUploadsArgs<'_>) -> Result<ListMultipartsInfo>;
    async fn new_multipart_upload(
        &self,
        ctx: &Ctx,
        bucket: &str,
        object: &str,
        options: ObjectOptions,
    ) -> Result<NewMultipartUploadResult>;
    async fn copy_object_part(&self, ctx: &Ctx, spec: CopyPartSpec<'_>) -> Result<PartInfo>;
    async fn put_object_part(
        &self,
        ctx: &Ctx,
        part: PartRef<'_>,
        data: PutObjReader,
        options: ObjectOptions,
    ) -> Result<PartInfo>;
    async fn get_multipart_info(
        &self,
        ctx: &Ctx,
        upload: UploadRef<'_>,
        options: ObjectOptions,
    ) -> Result<MultipartInfo>;
    async fn list_object_parts(
        &self,
        ctx: &Ctx,
        upload: UploadRef<'_>,
        page: PartsPage,
        options: ObjectOptions,
    ) -> Result<ListPartsInfo>;
    async fn abort_multipart_upload(&self, ctx: &Ctx, upload: UploadRef<'_>, options: ObjectOptions) -> Result<()>;
    async fn complete_multipart_upload(
        &self,
        ctx: &Ctx,
        upload: UploadRef<'_>,
        uploaded_parts: Vec<CompletePart>,
        options: ObjectOptions,
    ) -> Result<ObjectInfo>;

    // return the disks belonging to pool and set.
    fn get_disks(&self, pool_idx: i32, set_idx: i32) -> Result<Vec<Arc<dyn StorageAPI>>>;
    fn set_drive_counts(&self) -> Vec<i32>; // list of erasure stripe size for each pool in order.

    // Healing operations.
    async fn heal_format(&self, ctx: &Ctx, dry_run: bool) -> Result<admin_types::HealResultItem>;
    async fn heal_bucket(&self, ctx: &Ctx, bucket: &str, options: admin_types::HealOpts) -> Result<admin_types::HealResultItem>;
    async fn heal_object(
        &self,
        ctx: &Ctx,
        object: ObjectRef<'_>,
        version_id: &str,
        options: admin_types::HealOpts,
    ) -> (admin_types::HealResultItem, Option<Error>); // like Go, the result accompanies a failure (bucket/object of the item)
    async fn heal_objects(
        &self,
        ctx: &Ctx,
        scope: BucketPrefix<'_>,
        options: admin_types::HealOpts,
        f: HealObjectFn,
    ) -> Result<()>;
    async fn check_abandoned_parts(
        &self,
        ctx: &Ctx,
        bucket: &str,
        object: &str,
        options: admin_types::HealOpts,
    ) -> Result<()>;

    // Returns health of the backend
    async fn health(&self, ctx: &Ctx, options: HealthOptions) -> HealthResult;

    // Metadata operations
    async fn put_object_metadata(
        &self,
        ctx: &Ctx,
        bucket: &str,
        object: &str,
        options: ObjectOptions,
    ) -> Result<ObjectInfo>;
    async fn decom_tiered_object(
        &self,
        ctx: &Ctx,
        object: ObjectRef<'_>,
        file_info: FileInfo,
        options: ObjectOptions,
    ) -> Result<()>;

    // ObjectTagging operations
    async fn put_object_tags(
        &self,
        ctx: &Ctx,
        object: ObjectRef<'_>,
        tags: &str,
        options: ObjectOptions,
    ) -> Result<ObjectInfo>;
    async fn get_object_tags(
        &self,
        ctx: &Ctx,
        bucket: &str,
        object: &str,
        options: ObjectOptions,
    ) -> Result<Option<tags::Tags>>;
    async fn delete_object_tags(
        &self,
        ctx: &Ctx,
        bucket: &str,
        object: &str,
        options: ObjectOptions,
    ) -> Result<ObjectInfo>;
}
