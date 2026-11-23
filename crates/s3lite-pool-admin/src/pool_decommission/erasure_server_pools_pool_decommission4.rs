use crate::prelude::*;
use crate::*;
use s3lite_ctx::Ctx;

/// Methods of `ErasureServerPools` that live in this crate (an extension of the type of a lower crate).
#[allow(async_fn_in_trait)]
pub trait ErasureServerPoolsPoolDecommission4 {
    // decommissionInBackground decommissions the pending buckets of pool idx. A
    // bucket that cannot be finished stays queued and does not stop the others:
    // the first such error is returned after the last bucket, so the
    // decommission fails and a retry resumes with what is left. A canceled
    // context returns at once.
    async fn decommission_in_background(&self, ctx: &Ctx, index: usize) -> Result<()>;
    // Decommissions one bucket. Its failure is returned as a value, a canceled context as an error.
    async fn decommission_bucket(&self, ctx: &Ctx, index: usize, bucket: &DecomBucketInfo) -> Result<Option<Error>>;
    // Removes the bucket from the pending buckets and persists that.
    async fn retire_bucket(&self, ctx: &Ctx, index: usize, bucket: &DecomBucketInfo);
    // removeFreeVersions removes the free versions of object from the pool
    // being decommissioned, as the scanner removes free versions: first the
    // remote object of each, then the free version. A free version is not moved.
    // In another pool it would be a delete marker on top of the object, and once
    // this pool is gone nothing would remove its remote object. A remote object
    // that is already gone is not an error.
    async fn remove_free_versions(&self, ctx: &Ctx, object: ObjectRef<'_>, free_versions: &[FileInfo]) -> Result<()>;
    async fn remove_free_version(&self, ctx: &Ctx, object: ObjectRef<'_>, free_version: &FileInfo) -> Result<()>;
    // checkAfterDecomBucket verifies that a source bucket's online drives are empty
    // before it is removed from the resumable decommission queue. ILM decisions
    // are deliberately not treated as an exemption: an expired version remains
    // until the expiry path has performed its logical delete, replication, and
    // tier cleanup.
    async fn check_after_decom_bucket(&self, ctx: &Ctx, index: usize, bucket_info: &DecomBucketInfo) -> Result<()>;
    async fn check_set_empty(&self, ctx: &Ctx, set: &ErasureObjects, bucket_info: &DecomBucketInfo) -> Result<()>;
    // Checks that the drive holds no object of the bucket; false when the drive is offline.
    // Quorum listings omit minority versions, and WalkDir can skip
    // unreadable metadata. Inspect physical directory entries instead:
    // even a corrupt or truncated xl.meta must keep this pool queued.
    async fn check_drive_empty(&self, ctx: &Ctx, disk: &Arc<dyn StorageAPI>, bucket_info: &DecomBucketInfo) -> Result<bool>;
    // Fails on object metadata; the directories among the entries are checked next.
    fn check_entries_empty(&self, bucket_info: &DecomBucketInfo, directory: &str, entries: &[String], pending: &mut Vec<String>) -> Result<()>;
    async fn check_after_decom(&self, ctx: &Ctx, index: usize) -> Result<()>;
    async fn do_decommission_in_routine(&self, ctx: &Ctx, index: usize);
    // Whether the decommission of the pool failed, after all its buckets were walked.
    async fn verify_decommission(&self, ctx: &Ctx, decommission_ctx: &Ctx, index: usize) -> bool;
    // Decommission - start decommission session.
    async fn decommission_pools(&self, ctx: &Ctx, indices: &[i32]) -> Result<()>;
    // Decommission all pools serially one after the other.
    async fn decommission_in_order(self: Arc<Self>, ctx: Ctx, indices: Vec<i32>);
}
