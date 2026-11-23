use s3lite_types::reloc::usage::ObjectToDelete;
use s3lite_bucket_rules::internal::bucket::lifecycle;

#[derive(Debug, Clone, Default)]
pub struct NoncurrentVersionsTask {
    pub bucket: String,
    pub versions: Vec<ObjectToDelete>,
    pub events: Vec<lifecycle::Event>,
}
