//! Stale bucket create guard (upstream #241): a create that is older than the deletion tombstone of the bucket must not
//! resurrect it. Hand-written, not part of the Go split.
use anyhow::anyhow;
use s3lite_erasure::cmd::TIME_SENTINEL;
use s3lite_kernel::domain::kernel::global_context::GLOBAL_CONTEXT;
use s3lite_ports::ports::cluster::PeerS3Client;
use s3lite_ports::ports::object::ObjectLayer;
use s3lite_service_core::cmd::site_replication_types::{SRError, sr_cause, time_is_zero};
use s3lite_types::cmd::is_err_bucket_not_found;
use s3lite_types::cmd::bucket_options::BucketOptions;
use s3lite_types::prelude::Result;
use s3lite_types::reloc::api_errors::ERR_SITE_REPLICATION_INVALID_REQUEST;
use base64::Engine as _;
use s3lite_crypto::internal::crypto::sse::Type as _;
use s3lite_erasure::prelude::ReaderPtr as _;
use s3lite_erasure::prelude::ReqInfoPtr as _;
use s3lite_erasure::prelude::Store as _;
use s3lite_erasure::prelude::Type as _;
use s3lite_hash::internal::hash::reader::part_02_impl_reader::ReaderPtr as _;
use s3lite_logger::internal::logger::reqinfo::ReqInfoPtr as _;
use s3lite_logger::internal::store::store::Store as _;
use s3lite_ports::prelude::ReaderPtr as _;
use s3lite_ports::prelude::ReqInfoPtr as _;
use s3lite_ports::prelude::Store as _;
use s3lite_ports::prelude::Type as _;
use s3lite_service_core::cmd::Type as _;
use s3lite_service_core::internal::logger::ReqInfoPtr as _;
use s3lite_service_core::prelude::ReaderPtr as _;
use s3lite_service_core::prelude::Store as _;
use s3lite_service_core::prelude::Type as _;
use s3lite_types::prelude::ReaderPtr as _;
use s3lite_types::prelude::ReqInfoPtr as _;
use s3lite_types::prelude::Store as _;
use s3lite_types::prelude::Type as _;
use std::sync::LazyLock;
use s3lite_time::Timestamp;
use std::sync::Arc;

/// errSRStaleBucketCreate: the create request is older than the bucket's deletion tombstone on this site.
pub static ERR_SR_STALE_BUCKET_CREATE: LazyLock<SRError> = LazyLock::new(|| SRError {
    cause: sr_cause(anyhow!("bucket create is older than the bucket deletion on this site")),
    code: ERR_SITE_REPLICATION_INVALID_REQUEST,
});

/// isStaleBucketCreate decides whether a create stamped `createdAt` lost against a deletion at `deletedAt`
/// (a zero `deletedAt` means no tombstone). The same order as the status view: a bucket is deleted when the deletion is
/// newer than the creation. A create without a usable timestamp (zero, or the Unix epoch sentinel a peer sends when
/// `createdAt` does not parse) cannot prove it is newer, so it is stale whenever a tombstone exists.
pub fn is_stale_bucket_create(created_at: Timestamp, deleted_at: Timestamp) -> bool {
    if time_is_zero(&deleted_at) {
        return false;
    }
    time_is_zero(&created_at) || created_at <= *TIME_SENTINEL || deleted_at > created_at
}

/// checkBucketCreateNotStale reads the deletion tombstone of `bucket` on this site and rejects a create that predates it.
pub async fn check_bucket_create_not_stale(obj_api: &Arc<dyn ObjectLayer>, bucket: &str, created_at: Timestamp) -> Result<()> {
    let options = BucketOptions { deleted: true, ..Default::default() };
    let deleted_at = match obj_api.get_bucket_info(&GLOBAL_CONTEXT, bucket, options).await {
        Ok(bi) if time_is_zero(&bi.created) => bi.deleted,
        Ok(_) => return Ok(()), // the bucket exists: the create is an idempotent update, there is nothing to resurrect
        Err(err) if is_err_bucket_not_found(&err) => return Ok(()),
        Err(err) => return Err(err),
    };
    if is_stale_bucket_create(created_at, deleted_at) {
        return Err(anyhow::Error::new(ERR_SR_STALE_BUCKET_CREATE.clone()));
    }
    Ok(())
}
