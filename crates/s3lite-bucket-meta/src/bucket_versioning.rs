//! PORT OF go-src/cmd/bucket-versioning.go (83 lines)
#![warn(unused_must_use)]
use crate::*;
use s3lite_service_core::cmd::BucketMetaSlot;
use s3lite_service_core::cmd::BucketVersioningSys;
use s3lite_bucket_rules::internal::bucket::versioning;
use s3lite_service_core::internal::logger;



/// NewBucketVersioningSys - creates new versioning system.
pub fn new_bucket_versioning_sys_over(metadata: BucketMetaSlot, runtime: &'static RuntimeState) -> BucketVersioningSys {
    BucketVersioningSys { meta: metadata, rt: runtime }
}

