use crate::cmd::BucketMetadata;

// The slot of the bucket metadata system: what the per-config views (versioning, object lock, policy, quota,
// lifecycle) read their bucket configuration through.
// The loads of bucket metadata in flight: concurrent readers of one bucket share the load of the first.
pub type BucketLoads = s3lite_rt::singleflight::Group<(BucketMetadata, Option<s3lite_errkit::Shared>)>;
