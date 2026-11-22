//! Items lowered out of `cmd/bucket_lifecycle/part_02_impl_expiry_state` so that the crates form a DAG (services split, phase A).

use s3lite_types::reloc::usage::ObjectToDelete;
use s3lite_bucket_rules::internal::bucket::lifecycle;

#[derive(Debug, Clone, Default)]
pub struct NoncurrentVersionsTask {
    pub bucket: String,
    pub versions: Vec<ObjectToDelete>,
    pub events: Vec<lifecycle::Event>,
}
