//! Stale bucket create guard (upstream #241): a create that is older than the deletion tombstone of the bucket must not
//! resurrect it. Hand-written, not part of the Go split.
use super::super::*;
use crate::prelude::*;
use std::sync::LazyLock;
use s3lite_time::Timestamp;
use std::sync::Arc;
use super::*;

/// errSRStaleBucketCreate: the create request is older than the bucket's deletion tombstone on this site.
pub static errSRStaleBucketCreate: LazyLock<SRError> = LazyLock::new(|| SRError {
    Cause: sr_cause(anyhow!("bucket create is older than the bucket deletion on this site")),
    Code: ErrSiteReplicationInvalidRequest,
});

/// isStaleBucketCreate decides whether a create stamped `createdAt` lost against a deletion at `deletedAt`
/// (a zero `deletedAt` means no tombstone). The same order as the status view: a bucket is deleted when the deletion is
/// newer than the creation. A create without a usable timestamp (zero, or the Unix epoch sentinel a peer sends when
/// `createdAt` does not parse) cannot prove it is newer, so it is stale whenever a tombstone exists.
pub fn isStaleBucketCreate(createdAt: Timestamp, deletedAt: Timestamp) -> bool {
    if timeIsZero(&deletedAt) {
        return false;
    }
    timeIsZero(&createdAt) || createdAt <= *timeSentinel || deletedAt > createdAt
}

/// checkBucketCreateNotStale reads the deletion tombstone of `bucket` on this site and rejects a create that predates it.
pub(crate) async fn checkBucketCreateNotStale(objAPI: &Arc<dyn ObjectLayer>, bucket: &str, createdAt: Timestamp) -> Result<()> {
    let opts = BucketOptions { Deleted: true, ..Default::default() };
    let deletedAt = match objAPI.GetBucketInfo(&GlobalContext, bucket, opts).await {
        Ok(bi) if timeIsZero(&bi.Created) => bi.Deleted,
        Ok(_) => return Ok(()), // the bucket exists: the create is an idempotent update, there is nothing to resurrect
        Err(err) if isErrBucketNotFound(&err) => return Ok(()),
        Err(err) => return Err(err),
    };
    if isStaleBucketCreate(createdAt, deletedAt) {
        return Err(anyhow::Error::new(errSRStaleBucketCreate.clone()));
    }
    Ok(())
}
