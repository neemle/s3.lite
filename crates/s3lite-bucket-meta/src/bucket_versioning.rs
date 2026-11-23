//! PORT OF go-src/cmd/bucket-versioning.go (83 lines)
#![warn(unused_must_use)]
use s3lite_service_core::cmd::hub_ports::HostPorts;
use base64::Engine as _;
use crate::cmd::BucketMetaSlot;
use crate::cmd::BucketVersioningSys;



/// NewBucketVersioningSys - creates new versioning system.
pub fn new_bucket_versioning_sys_over(metadata: BucketMetaSlot, runtime: HostPorts<'static>) -> BucketVersioningSys {
    BucketVersioningSys { meta: metadata, rt: runtime }
}

