// Rust-only: Go satisfies the ObjectLayer interface structurally; here the trait is
// implemented by forwarding to the inherent erasureServerPools methods (inherent
// methods win method resolution, so `self.X(..)` below is the inherent one).
use super::super::*;
use crate::prelude::*;
use crate::vendor::context::Context;
use super::*;
use async_trait::async_trait;
use crate::minio_go::pkg::tags;
use crate::vendor::net_http as http;
use crate::madmin;

#[async_trait]
impl ObjectLayer for erasureServerPools {
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }

    fn NewNSLock(&self, bucket: &str, objects: &[&str]) -> Arc<dyn RWLocker> {
        self.NewNSLock(bucket, objects)
    }
    fn NewObjectNSLock(&self, bucket: &str, object: &str) -> Arc<dyn RWLocker> {
        self.NewObjectNSLock(bucket, object)
    }
    async fn lockObjects(&self, ctx: &Context, reqs: &[objectLockRequest]) -> Result<(LockContext, Box<dyn FnOnce() + Send>)> {
        self.lockObjects(ctx, reqs.to_vec()).await
    }
    async fn prepareCopyObject(&self, ctx: &Context, srcBucket: &str, srcObject: &str, dstBucket: &str, dstObject: &str, srcInfo: ObjectInfo, srcOpts: ObjectOptions, dstOpts: ObjectOptions) -> Result<copyObjectPlan> {
        self.prepareCopyObject(ctx, srcBucket, srcObject, dstBucket, dstObject, &srcInfo, &srcOpts, &dstOpts).await
    }

    async fn Shutdown(&self, ctx: &Context) -> Result<()> {
        self.Shutdown(ctx).await
    }
    async fn NSScanner(&self, ctx: &Context, updates: tokio::sync::mpsc::Sender<DataUsageInfo>, wantCycle: u32, scanMode: madmin::HealScanMode) -> Result<()> {
        self.NSScanner(ctx, updates, wantCycle, scanMode).await
    }
    fn BackendInfo(&self) -> madmin::BackendInfo {
        self.BackendInfo()
    }
    fn Legacy(&self) -> bool {
        self.Legacy()
    }
    async fn StorageInfo(&self, ctx: &Context, metrics: bool) -> StorageInfo {
        self.StorageInfo(ctx, metrics).await
    }
    async fn LocalStorageInfo(&self, ctx: &Context, metrics: bool) -> StorageInfo {
        self.LocalStorageInfo(ctx, metrics).await
    }

    async fn MakeBucket(&self, ctx: &Context, bucket: &str, opts: MakeBucketOptions) -> Result<()> {
        self.MakeBucket(ctx, bucket, opts).await
    }
    async fn GetBucketInfo(&self, ctx: &Context, bucket: &str, opts: BucketOptions) -> Result<BucketInfo> {
        self.GetBucketInfo(ctx, bucket, opts).await
    }
    async fn ListBuckets(&self, ctx: &Context, opts: BucketOptions) -> Result<Vec<BucketInfo>> {
        self.ListBuckets(ctx, opts).await
    }
    async fn DeleteBucket(&self, ctx: &Context, bucket: &str, opts: DeleteBucketOptions) -> Result<()> {
        self.DeleteBucket(ctx, bucket, opts).await
    }
    async fn ListObjects(&self, ctx: &Context, bucket: &str, prefix: &str, marker: &str, delimiter: &str, maxKeys: i32) -> Result<ListObjectsInfo> {
        self.ListObjects(ctx, bucket, prefix, marker, delimiter, maxKeys).await
    }
    async fn ListObjectsV2(&self, ctx: &Context, bucket: &str, prefix: &str, continuationToken: &str, delimiter: &str, maxKeys: i32, fetchOwner: bool, startAfter: &str) -> Result<ListObjectsV2Info> {
        self.ListObjectsV2(ctx, bucket, prefix, continuationToken, delimiter, maxKeys, fetchOwner, startAfter).await
    }
    async fn ListObjectVersions(&self, ctx: &Context, bucket: &str, prefix: &str, marker: &str, versionMarker: &str, delimiter: &str, maxKeys: i32) -> Result<ListObjectVersionsInfo> {
        self.ListObjectVersions(ctx, bucket, prefix, marker, versionMarker, delimiter, maxKeys).await
    }
    async fn Walk(&self, ctx: &Context, bucket: &str, prefix: &str, results: tokio::sync::mpsc::Sender<itemOrErr<ObjectInfo>>, opts: WalkOptions) -> Result<()> {
        self.Walk(ctx, bucket, prefix, results, opts).await
    }

    async fn GetObjectNInfo(&self, ctx: &Context, bucket: &str, object: &str, rs: Option<HTTPRangeSpec>, h: http::Header, opts: ObjectOptions) -> Result<GetObjectReader> {
        self.GetObjectNInfo(ctx, bucket, object, rs.as_ref(), h, opts).await
    }
    async fn GetObjectInfo(&self, ctx: &Context, bucket: &str, object: &str, opts: ObjectOptions) -> Result<ObjectInfo> {
        self.GetObjectInfo(ctx, bucket, object, opts).await
    }
    async fn PutObject(&self, ctx: &Context, bucket: &str, object: &str, data: PutObjReader, opts: ObjectOptions) -> Result<ObjectInfo> {
        let mut data = data;
        self.PutObject(ctx, bucket, object, &mut data, opts).await
    }
    async fn CopyObject(&self, ctx: &Context, srcBucket: &str, srcObject: &str, destBucket: &str, destObject: &str, srcInfo: ObjectInfo, srcOpts: ObjectOptions, dstOpts: ObjectOptions) -> Result<ObjectInfo> {
        self.CopyObject(ctx, srcBucket, srcObject, destBucket, destObject, srcInfo, srcOpts, dstOpts).await
    }
    async fn DeleteObject(&self, ctx: &Context, bucket: &str, object: &str, opts: ObjectOptions) -> Result<ObjectInfo> {
        self.DeleteObject(ctx, bucket, object, opts).await
    }
    async fn DeleteObjects(&self, ctx: &Context, bucket: &str, objects: Vec<ObjectToDelete>, opts: ObjectOptions) -> (Vec<DeletedObject>, Vec<Option<Error>>) {
        self.DeleteObjects(ctx, bucket, objects, opts).await
    }
    async fn TransitionObject(&self, ctx: &Context, bucket: &str, object: &str, opts: ObjectOptions) -> Result<()> {
        self.TransitionObject(ctx, bucket, object, opts).await
    }
    async fn RestoreTransitionedObject(&self, ctx: &Context, bucket: &str, object: &str, opts: ObjectOptions) -> Result<()> {
        self.RestoreTransitionedObject(ctx, bucket, object, opts).await
    }
    async fn restoreRequest(&self, ctx: &Context, bucket: &str, object: &str, opts: ObjectOptions, target: ObjectInfo) -> Result<restoreRequestStatus> {
        self.restoreRequest(ctx, bucket, object, opts, &target).await
    }

    async fn ListMultipartUploads(&self, ctx: &Context, bucket: &str, prefix: &str, keyMarker: &str, uploadIDMarker: &str, delimiter: &str, maxUploads: i32) -> Result<ListMultipartsInfo> {
        self.ListMultipartUploads(ctx, bucket, prefix, keyMarker, uploadIDMarker, delimiter, maxUploads).await
    }
    async fn NewMultipartUpload(&self, ctx: &Context, bucket: &str, object: &str, opts: ObjectOptions) -> Result<NewMultipartUploadResult> {
        self.NewMultipartUpload(ctx, bucket, object, opts).await
    }
    async fn CopyObjectPart(&self, ctx: &Context, srcBucket: &str, srcObject: &str, destBucket: &str, destObject: &str, uploadID: &str, partID: i32,
        startOffset: i64, length: i64, srcInfo: ObjectInfo, srcOpts: ObjectOptions, dstOpts: ObjectOptions) -> Result<PartInfo> {
        let mut srcInfo = srcInfo;
        self.CopyObjectPart(ctx, srcBucket, srcObject, destBucket, destObject, uploadID, partID, startOffset, length, &mut srcInfo, srcOpts, dstOpts).await
    }
    async fn PutObjectPart(&self, ctx: &Context, bucket: &str, object: &str, uploadID: &str, partID: i32, data: PutObjReader, opts: ObjectOptions) -> Result<PartInfo> {
        let mut data = data;
        self.PutObjectPart(ctx, bucket, object, uploadID, partID, &mut data, opts).await
    }
    async fn GetMultipartInfo(&self, ctx: &Context, bucket: &str, object: &str, uploadID: &str, opts: ObjectOptions) -> Result<MultipartInfo> {
        self.GetMultipartInfo(ctx, bucket, object, uploadID, opts).await
    }
    async fn ListObjectParts(&self, ctx: &Context, bucket: &str, object: &str, uploadID: &str, partNumberMarker: i32, maxParts: i32, opts: ObjectOptions) -> Result<ListPartsInfo> {
        self.ListObjectParts(ctx, bucket, object, uploadID, partNumberMarker, maxParts, opts).await
    }
    async fn AbortMultipartUpload(&self, ctx: &Context, bucket: &str, object: &str, uploadID: &str, opts: ObjectOptions) -> Result<()> {
        self.AbortMultipartUpload(ctx, bucket, object, uploadID, opts).await
    }
    async fn CompleteMultipartUpload(&self, ctx: &Context, bucket: &str, object: &str, uploadID: &str, uploadedParts: Vec<CompletePart>, opts: ObjectOptions) -> Result<ObjectInfo> {
        self.CompleteMultipartUpload(ctx, bucket, object, uploadID, uploadedParts, opts).await
    }

    fn GetDisks(&self, poolIdx: i32, setIdx: i32) -> Result<Vec<Arc<dyn StorageAPI>>> {
        let disks = self.GetDisks(poolIdx as usize, setIdx as usize)?;
        Ok(disks.into_iter().flatten().collect())
    }
    fn SetDriveCounts(&self) -> Vec<i32> {
        self.SetDriveCounts()
    }

    async fn HealFormat(&self, ctx: &Context, dryRun: bool) -> Result<madmin::HealResultItem> {
        self.HealFormat(ctx, dryRun).await
    }
    async fn HealBucket(&self, ctx: &Context, bucket: &str, opts: madmin::HealOpts) -> Result<madmin::HealResultItem> {
        self.HealBucket(ctx, bucket, opts).await
    }
    async fn HealObject(&self, ctx: &Context, bucket: &str, object: &str, versionID: &str, opts: madmin::HealOpts) -> Result<madmin::HealResultItem> {
        self.HealObject(ctx, bucket, object, versionID, opts).await
    }
    async fn HealObjects(&self, ctx: &Context, bucket: &str, prefix: &str, opts: madmin::HealOpts, f: HealObjectFn) -> Result<()> {
        self.HealObjects(ctx, bucket, prefix, opts, f).await
    }
    async fn CheckAbandonedParts(&self, ctx: &Context, bucket: &str, object: &str, opts: madmin::HealOpts) -> Result<()> {
        self.CheckAbandonedParts(ctx, bucket, object, opts).await
    }

    async fn Health(&self, ctx: &Context, opts: HealthOptions) -> HealthResult {
        self.Health(ctx, opts).await
    }

    async fn PutObjectMetadata(&self, ctx: &Context, bucket: &str, object: &str, opts: ObjectOptions) -> Result<ObjectInfo> {
        self.PutObjectMetadata(ctx, bucket, object, opts).await
    }
    async fn DecomTieredObject(&self, ctx: &Context, bucket: &str, object: &str, fi: FileInfo, opts: ObjectOptions) -> Result<()> {
        self.DecomTieredObject(ctx, bucket, object, fi, opts).await
    }

    async fn PutObjectTags(&self, ctx: &Context, bucket: &str, object: &str, tags: &str, opts: ObjectOptions) -> Result<ObjectInfo> {
        self.PutObjectTags(ctx, bucket, object, tags, opts).await
    }
    async fn GetObjectTags(&self, ctx: &Context, bucket: &str, object: &str, opts: ObjectOptions) -> Result<Option<tags::Tags>> {
        self.GetObjectTags(ctx, bucket, object, opts).await.map(Some)
    }
    async fn DeleteObjectTags(&self, ctx: &Context, bucket: &str, object: &str, opts: ObjectOptions) -> Result<ObjectInfo> {
        self.DeleteObjectTags(ctx, bucket, object, opts).await
    }
}
