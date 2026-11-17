// Rust-only: Go satisfies the ObjectLayer interface structurally; here the trait is
// implemented by forwarding to the inherent erasureServerPools methods (inherent
// methods win method resolution, so `self.X(..)` below is the inherent one).
use super::super::*;
use crate::prelude::*;
use s3lite_ctx::Ctx;
use super::*;
use async_trait::async_trait;
use crate::s3_client::pkg::tags;
use crate::admin_types;

#[async_trait]
impl ObjectLayer for erasureServerPools {
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }

    fn sys_dirs(&self) -> &SysDirs {
        &self.deps.sys
    }

    fn NewNSLock(&self, bucket: &str, objects: &[&str]) -> Arc<dyn RWLocker> {
        self.NewNSLock(bucket, objects)
    }
    fn NewObjectNSLock(&self, bucket: &str, object: &str) -> Arc<dyn RWLocker> {
        self.NewObjectNSLock(bucket, object)
    }
    async fn lockObjects(&self, ctx: &Ctx, reqs: &[objectLockRequest]) -> Result<(LockContext, Box<dyn FnOnce() + Send>)> {
        self.lockObjects(ctx, reqs.to_vec()).await
    }
    async fn prepareCopyObject(&self, ctx: &Ctx, spec: CopySpec<'_>) -> Result<copyObjectPlan> {
        let srcBucket = spec.srcBucket;
        let srcObject = spec.srcObject;
        let dstBucket = spec.dstBucket;
        let dstObject = spec.dstObject;
        let srcInfo = spec.srcInfo;
        let srcOpts = spec.srcOpts;
        let dstOpts = spec.dstOpts;
        self.prepareCopyObject(ctx, srcBucket, srcObject, dstBucket, dstObject, &srcInfo, &srcOpts, &dstOpts).await
    }

    async fn Shutdown(&self, ctx: &Ctx) -> Result<()> {
        self.Shutdown(ctx).await
    }
    async fn NSScanner(&self, ctx: &Ctx, updates: tokio::sync::mpsc::Sender<DataUsageInfo>, wantCycle: u32, scanMode: admin_types::HealScanMode) -> Result<()> {
        self.NSScanner(ctx, updates, wantCycle, scanMode).await
    }
    fn BackendInfo(&self) -> admin_types::BackendInfo {
        self.BackendInfo()
    }
    fn Legacy(&self) -> bool {
        self.Legacy()
    }
    async fn StorageInfo(&self, ctx: &Ctx, metrics: bool) -> StorageInfo {
        self.StorageInfo(ctx, metrics).await
    }
    async fn LocalStorageInfo(&self, ctx: &Ctx, metrics: bool) -> StorageInfo {
        self.LocalStorageInfo(ctx, metrics).await
    }

    async fn MakeBucket(&self, ctx: &Ctx, bucket: &str, opts: MakeBucketOptions) -> Result<()> {
        self.MakeBucket(ctx, bucket, opts).await
    }
    async fn GetBucketInfo(&self, ctx: &Ctx, bucket: &str, opts: BucketOptions) -> Result<BucketInfo> {
        self.GetBucketInfo(ctx, bucket, opts).await
    }
    async fn ListBuckets(&self, ctx: &Ctx, opts: BucketOptions) -> Result<Vec<BucketInfo>> {
        self.ListBuckets(ctx, opts).await
    }
    async fn DeleteBucket(&self, ctx: &Ctx, bucket: &str, opts: DeleteBucketOptions) -> Result<()> {
        self.DeleteBucket(ctx, bucket, opts).await
    }
    async fn ListObjects(&self, ctx: &Ctx, args: ListObjectsArgs<'_>) -> Result<ListObjectsInfo> {
        let bucket = args.bucket;
        let prefix = args.prefix;
        let marker = args.marker;
        let delimiter = args.delimiter;
        let maxKeys = args.maxKeys;
        self.ListObjects(ctx, bucket, prefix, marker, delimiter, maxKeys).await
    }
    async fn ListObjectsV2(&self, ctx: &Ctx, args: ListObjectsV2Args<'_>) -> Result<ListObjectsV2Info> {
        let bucket = args.bucket;
        let prefix = args.prefix;
        let continuationToken = args.continuationToken;
        let delimiter = args.delimiter;
        let maxKeys = args.maxKeys;
        let fetchOwner = args.fetchOwner;
        let startAfter = args.startAfter;
        self.ListObjectsV2(ctx, bucket, prefix, continuationToken, delimiter, maxKeys, fetchOwner, startAfter).await
    }
    async fn ListObjectVersions(&self, ctx: &Ctx, args: ListVersionsArgs<'_>) -> Result<ListObjectVersionsInfo> {
        let bucket = args.bucket;
        let prefix = args.prefix;
        let marker = args.marker;
        let versionMarker = args.versionMarker;
        let delimiter = args.delimiter;
        let maxKeys = args.maxKeys;
        self.ListObjectVersions(ctx, bucket, prefix, marker, versionMarker, delimiter, maxKeys).await
    }
    async fn Walk(&self, ctx: &Ctx, scope: BucketPrefix<'_>, results: tokio::sync::mpsc::Sender<itemOrErr<ObjectInfo>>, opts: WalkOptions) -> Result<()> {
        let bucket = scope.bucket;
        let prefix = scope.prefix;
        self.Walk(ctx, bucket, prefix, results, opts).await
    }

    async fn GetObjectNInfo(&self, ctx: &Ctx, obj: ObjectRef<'_>, req: ReadRequest, opts: ObjectOptions) -> Result<GetObjectReader> {
        let bucket = obj.bucket;
        let object = obj.object;
        let rs = req.rs;
        let mut h = crate::vendor::net_http::Header::new();
        h.set_from_header_map(&req.h);
        self.GetObjectNInfo(ctx, bucket, object, rs.as_ref(), h, opts).await
    }
    async fn GetObjectInfo(&self, ctx: &Ctx, bucket: &str, object: &str, opts: ObjectOptions) -> Result<ObjectInfo> {
        self.GetObjectInfo(ctx, bucket, object, opts).await
    }
    async fn PutObject(&self, ctx: &Ctx, obj: ObjectRef<'_>, data: PutObjReader, opts: ObjectOptions) -> Result<ObjectInfo> {
        let bucket = obj.bucket;
        let object = obj.object;
        let mut data = data;
        self.PutObject(ctx, bucket, object, &mut data, opts).await
    }
    async fn CopyObject(&self, ctx: &Ctx, spec: CopySpec<'_>) -> Result<ObjectInfo> {
        let srcBucket = spec.srcBucket;
        let srcObject = spec.srcObject;
        let destBucket = spec.dstBucket;
        let destObject = spec.dstObject;
        let srcInfo = spec.srcInfo;
        let srcOpts = spec.srcOpts;
        let dstOpts = spec.dstOpts;
        self.CopyObject(ctx, srcBucket, srcObject, destBucket, destObject, srcInfo, srcOpts, dstOpts).await
    }
    async fn DeleteObject(&self, ctx: &Ctx, bucket: &str, object: &str, opts: ObjectOptions) -> Result<ObjectInfo> {
        self.DeleteObject(ctx, bucket, object, opts).await
    }
    async fn DeleteObjects(&self, ctx: &Ctx, bucket: &str, objects: Vec<ObjectToDelete>, opts: ObjectOptions) -> (Vec<DeletedObject>, Vec<Option<Error>>) {
        self.DeleteObjects(ctx, bucket, objects, opts).await
    }
    async fn TransitionObject(&self, ctx: &Ctx, bucket: &str, object: &str, opts: ObjectOptions) -> Result<()> {
        self.TransitionObject(ctx, bucket, object, opts).await
    }
    async fn RestoreTransitionedObject(&self, ctx: &Ctx, bucket: &str, object: &str, opts: ObjectOptions) -> Result<()> {
        self.RestoreTransitionedObject(ctx, bucket, object, opts).await
    }
    async fn restoreRequest(&self, ctx: &Ctx, obj: ObjectRef<'_>, opts: ObjectOptions, target: ObjectInfo) -> Result<restoreRequestStatus> {
        let bucket = obj.bucket;
        let object = obj.object;
        self.restoreRequest(ctx, bucket, object, opts, &target).await
    }

    async fn ListMultipartUploads(&self, ctx: &Ctx, args: ListUploadsArgs<'_>) -> Result<ListMultipartsInfo> {
        let bucket = args.bucket;
        let prefix = args.prefix;
        let keyMarker = args.keyMarker;
        let uploadIDMarker = args.uploadIDMarker;
        let delimiter = args.delimiter;
        let maxUploads = args.maxUploads;
        self.ListMultipartUploads(ctx, bucket, prefix, keyMarker, uploadIDMarker, delimiter, maxUploads).await
    }
    async fn NewMultipartUpload(&self, ctx: &Ctx, bucket: &str, object: &str, opts: ObjectOptions) -> Result<NewMultipartUploadResult> {
        self.NewMultipartUpload(ctx, bucket, object, opts).await
    }
    async fn CopyObjectPart(&self, ctx: &Ctx, spec: CopyPartSpec<'_>) -> Result<PartInfo> {
        let srcBucket = spec.copy.srcBucket;
        let srcObject = spec.copy.srcObject;
        let destBucket = spec.copy.dstBucket;
        let destObject = spec.copy.dstObject;
        let uploadID = spec.uploadID;
        let partID = spec.partID;
        let startOffset = spec.startOffset;
        let length = spec.length;
        let srcInfo = spec.copy.srcInfo;
        let srcOpts = spec.copy.srcOpts;
        let dstOpts = spec.copy.dstOpts;
        let mut srcInfo = srcInfo;
        self.CopyObjectPart(ctx, srcBucket, srcObject, destBucket, destObject, uploadID, partID, startOffset, length, &mut srcInfo, srcOpts, dstOpts).await
    }
    async fn PutObjectPart(&self, ctx: &Ctx, part: PartRef<'_>, data: PutObjReader, opts: ObjectOptions) -> Result<PartInfo> {
        let bucket = part.upload.bucket;
        let object = part.upload.object;
        let uploadID = part.upload.uploadID;
        let partID = part.partID;
        let mut data = data;
        self.PutObjectPart(ctx, bucket, object, uploadID, partID, &mut data, opts).await
    }
    async fn GetMultipartInfo(&self, ctx: &Ctx, upload: UploadRef<'_>, opts: ObjectOptions) -> Result<MultipartInfo> {
        let bucket = upload.bucket;
        let object = upload.object;
        let uploadID = upload.uploadID;
        self.GetMultipartInfo(ctx, bucket, object, uploadID, opts).await
    }
    async fn ListObjectParts(&self, ctx: &Ctx, upload: UploadRef<'_>, page: PartsPage, opts: ObjectOptions) -> Result<ListPartsInfo> {
        let bucket = upload.bucket;
        let object = upload.object;
        let uploadID = upload.uploadID;
        let partNumberMarker = page.partNumberMarker;
        let maxParts = page.maxParts;
        self.ListObjectParts(ctx, bucket, object, uploadID, partNumberMarker, maxParts, opts).await
    }
    async fn AbortMultipartUpload(&self, ctx: &Ctx, upload: UploadRef<'_>, opts: ObjectOptions) -> Result<()> {
        let bucket = upload.bucket;
        let object = upload.object;
        let uploadID = upload.uploadID;
        self.AbortMultipartUpload(ctx, bucket, object, uploadID, opts).await
    }
    async fn CompleteMultipartUpload(&self, ctx: &Ctx, upload: UploadRef<'_>, uploadedParts: Vec<CompletePart>, opts: ObjectOptions) -> Result<ObjectInfo> {
        let bucket = upload.bucket;
        let object = upload.object;
        let uploadID = upload.uploadID;
        self.CompleteMultipartUpload(ctx, bucket, object, uploadID, uploadedParts, opts).await
    }

    fn GetDisks(&self, poolIdx: i32, setIdx: i32) -> Result<Vec<Arc<dyn StorageAPI>>> {
        let disks = self.GetDisks(poolIdx as usize, setIdx as usize)?;
        Ok(disks.into_iter().flatten().collect())
    }
    fn SetDriveCounts(&self) -> Vec<i32> {
        self.SetDriveCounts()
    }

    async fn HealFormat(&self, ctx: &Ctx, dryRun: bool) -> Result<admin_types::HealResultItem> {
        self.HealFormat(ctx, dryRun).await
    }
    async fn HealBucket(&self, ctx: &Ctx, bucket: &str, opts: admin_types::HealOpts) -> Result<admin_types::HealResultItem> {
        self.HealBucket(ctx, bucket, opts).await
    }
    async fn HealObject(&self, ctx: &Ctx, obj: ObjectRef<'_>, versionID: &str, opts: admin_types::HealOpts) -> (admin_types::HealResultItem, Option<Error>) {
        let bucket = obj.bucket;
        let object = obj.object;
        self.HealObject(ctx, bucket, object, versionID, opts).await
    }
    async fn HealObjects(&self, ctx: &Ctx, scope: BucketPrefix<'_>, opts: admin_types::HealOpts, f: HealObjectFn) -> Result<()> {
        let bucket = scope.bucket;
        let prefix = scope.prefix;
        self.HealObjects(ctx, bucket, prefix, opts, f).await
    }
    async fn CheckAbandonedParts(&self, ctx: &Ctx, bucket: &str, object: &str, opts: admin_types::HealOpts) -> Result<()> {
        self.CheckAbandonedParts(ctx, bucket, object, opts).await
    }

    async fn Health(&self, ctx: &Ctx, opts: HealthOptions) -> HealthResult {
        self.Health(ctx, opts).await
    }

    async fn PutObjectMetadata(&self, ctx: &Ctx, bucket: &str, object: &str, opts: ObjectOptions) -> Result<ObjectInfo> {
        self.PutObjectMetadata(ctx, bucket, object, opts).await
    }
    async fn DecomTieredObject(&self, ctx: &Ctx, obj: ObjectRef<'_>, fi: FileInfo, opts: ObjectOptions) -> Result<()> {
        let bucket = obj.bucket;
        let object = obj.object;
        self.DecomTieredObject(ctx, bucket, object, fi, opts).await
    }

    async fn PutObjectTags(&self, ctx: &Ctx, obj: ObjectRef<'_>, tags: &str, opts: ObjectOptions) -> Result<ObjectInfo> {
        let bucket = obj.bucket;
        let object = obj.object;
        self.PutObjectTags(ctx, bucket, object, tags, opts).await
    }
    async fn GetObjectTags(&self, ctx: &Ctx, bucket: &str, object: &str, opts: ObjectOptions) -> Result<Option<tags::Tags>> {
        self.GetObjectTags(ctx, bucket, object, opts).await.map(Some)
    }
    async fn DeleteObjectTags(&self, ctx: &Ctx, bucket: &str, object: &str, opts: ObjectOptions) -> Result<ObjectInfo> {
        self.DeleteObjectTags(ctx, bucket, object, opts).await
    }
}
