//! PORT OF go-src/cmd/bucket-versioning.go (83 lines)
#![warn(unused_must_use)]
use super::*;
use crate::prelude::*;
use crate::*;
use crate::cmd::BucketMetaSlot;
use crate::cmd::BucketVersioningSys;



/// NewBucketVersioningSys - creates new versioning system.
pub fn new_bucket_versioning_sys_over(metadata: BucketMetaSlot, runtime: &'static RuntimeState) -> BucketVersioningSys {
    BucketVersioningSys { meta: metadata, rt: runtime }
}

